// Sorts the loose files of a folder that runs automations into worknodes, and can put the last sort back.
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};

use super::add::mark_worknode;
use super::sort_place::{check_sortable, holds_untracked, needs_number};
use super::{child_rel, ensure_free, finish, load_synced_at, locate, persist, scope, Mutation};
use crate::domain::config::{DATA_DIR, OWNER_KEYS};
use crate::domain::error::{FmError, R};
use crate::domain::names::{next_track_number, sanitize_train_case, untracked_parts};
use crate::domain::project_group::{group, Tier};
use crate::domain::tree_types::child_entries;
use crate::infra::fs_safe::{dir_entries, io_err, join_rel, pin_into, pin_links, resolve, validate_component, write_atomic, Journal, StorageLock};
use crate::infra::scan::visible_folders;
use crate::infra::storage::info::write_info;
use crate::services::tree::depth;
use crate::services::tree::tree_store::{self, delete_key, get_node, get_node_mut};

const UNDO_FILENAME: &str = "last-project-sort.json";
const OWNER_UNKNOWN: &str = "unknown";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGroup {
    pub name: String,
    pub files: Vec<String>,
    pub tier: Tier,
    pub owner: Option<String>,
    pub owner_conflict: bool,
    pub created: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPlan {
    pub name: String,
    pub files: Vec<String>,
    pub owner: Option<String>,
    pub created: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct LastSort {
    folder: Vec<String>,
    projects: Vec<ProjectPlan>,
}

fn undo_file(root: &Path) -> PathBuf {
    root.join(DATA_DIR).join(UNDO_FILENAME)
}

pub fn preview_project_groups(root: &Path, folder: &[String]) -> R<Vec<ProjectGroup>> {
    let dir = join_rel(root, folder);
    let mut names = dir_entries(&dir, "list folder")?.filter_map(|e| e.map(|e| e.path().is_file().then(|| e.file_name().to_string_lossy().into_owned())).transpose()).collect::<R<Vec<_>>>()?;
    names.sort();
    Ok(group(&names)
        .into_iter()
        .map(|g| ProjectGroup {
            name: format!("PJ_{}", g.title),
            files: g.members.iter().map(|&m| names[m].clone()).collect(),
            tier: g.tier,
            owner: g.owner,
            owner_conflict: g.owner_conflict,
            created: g.created,
        })
        .collect())
}

fn free_name(dir: &Path, node: Option<&Mapping>, wanted: &str) -> R<String> {
    let mut name = wanted.to_string();
    for n in 2.. {
        match ensure_free(dir, node, &name, &[]) {
            Err(FmError::AlreadyExists { .. }) => name = format!("{wanted}-{n}"),
            other => return other.map(|()| name),
        }
    }
    unreachable!("the counter never ends")
}

fn fill_project(dir: &Path, plan: &ProjectPlan, parent: &str) -> R<()> {
    let owner = plan.owner.as_deref().unwrap_or(OWNER_UNKNOWN);
    let mut updates: Vec<(&[&str], &str, Option<Value>)> = vec![(&OWNER_KEYS, "owner", Some(owner.into()))];
    if let Some(created) = &plan.created {
        updates.push((&["created"], "created", Some(created.as_str().into())));
    }
    write_info(dir, &updates)?;
    mark_worknode(dir, parent, "in-progress")
}

// Written as the name tidy leaves a worknode, so it never renames the folder the undo looks for.
fn numbered_name(dir: &Path, node: Option<&Mapping>, project: &str) -> R<String> {
    let Some((tracker, title)) = untracked_parts(project) else { return Ok(project.to_string()) };
    let mut taken = visible_folders(dir)?;
    taken.extend(node.into_iter().flat_map(child_entries).map(|(name, _)| name.to_string()));
    let title = sanitize_train_case(&title.replace('_', "-").replace(['(', ')', '[', ']'], ""));
    let number = next_track_number(tracker, &taken);
    Ok(if title.is_empty() { format!("{tracker}{number:03}") } else { format!("{tracker}{number:03}_{title}") })
}

// Past the depth limit the tree lists nothing.
fn list_project(root: &Path, data: &mut Mapping, folder: &[String], name: &str) -> R<()> {
    let rel = child_rel(folder, name);
    if rel.len() > depth::limit(root)? {
        return Ok(());
    }
    let mut entry = Mapping::new();
    entry.insert("type".into(), "WKB".into());
    tree_store::sync_subtree(root, &rel, &mut entry)?;
    get_node_mut(data, folder).ok_or_else(|| FmError::NotFound { rel_parts: folder.to_vec() })?.insert(name.into(), entry.into());
    Ok(())
}

// An empty project in a review folder, made as the sort makes them, for files a run brings from elsewhere.
pub(crate) fn add_untracked(root: &Path, parent: &[String], plan: &ProjectPlan) -> R<Vec<String>> {
    const OP: &str = "add project";
    let _lock = StorageLock::acquire(root)?;
    let (mut data, synced) = load_synced_at(root, parent)?;
    let to = locate(root, &data, parent)?;
    if to.ghost {
        return Err(FmError::GhostNotAllowed { op: OP.to_string() });
    }
    if !holds_untracked(root, &data, parent)? {
        return Err(FmError::Locked { rel_parts: parent.to_vec(), node_type: to.node_type });
    }
    validate_component(&plan.name)?;
    let name = free_name(&to.abs, get_node(&data, parent), &plan.name)?;
    let dir = to.abs.join(&name);
    let mut journal = Journal::new();
    journal.mkdir_in(root, &dir)?;
    if let Err(e) = fill_project(&dir, plan, &parent.join("/")).and_then(|()| list_project(root, &mut data, parent, &name)) {
        return Err(journal.abort(OP, e));
    }
    let rel = child_rel(parent, &name);
    persist(root, &data, journal, OP, &scope(&synced, vec![rel.clone()]))?;
    Ok(rel)
}

pub fn apply_project_groups(root: &Path, folder: &[String], plans: &[ProjectPlan]) -> R<Mutation> {
    let _lock = StorageLock::acquire(root)?;
    let (mut data, synced) = load_synced_at(root, folder)?;
    check_sortable(root, &data, folder)?;
    let to = locate(root, &data, folder)?;
    if to.ghost {
        return Err(FmError::GhostNotAllowed { op: "sort into projects".to_string() });
    }
    let numbered = needs_number(root, &data, folder)?;
    let mut journal = Journal::new();
    let mut placed = Vec::new();
    let mut made = Vec::new();
    for plan in plans {
        let attempt = (|| {
            if untracked_parts(&plan.name).is_none() {
                return Err(FmError::InvalidName { name: plan.name.clone(), reason: "a project in a review folder has no track number".to_string() });
            }
            validate_component(&plan.name)?;
            let wanted = if numbered { numbered_name(&to.abs, get_node(&data, folder), &plan.name)? } else { plan.name.clone() };
            let name = free_name(&to.abs, get_node(&data, folder), &wanted)?;
            let dir = to.abs.join(&name);
            journal.mkdir_in(root, &dir)?;
            // Renames are quick, so the new project and the folder its files come from stay held for its whole fill.
            let _pin = pin_into(root, &dir)?;
            for file in &plan.files {
                validate_component(file)?;
                journal.rename(&to.abs.join(file), &dir.join(file))?;
            }
            fill_project(&dir, plan, &folder.join("/"))?;
            Ok(name)
        })();
        let name = match attempt {
            Ok(name) => name,
            Err(e) => return Err(journal.abort("sort into projects", e)),
        };
        let rel = child_rel(folder, &name);
        if let Err(e) = list_project(root, &mut data, folder, &name) {
            return Err(journal.abort("sort into projects", e));
        }
        placed.push(ProjectPlan { name, ..plan.clone() });
        made.push(rel);
    }
    let mut touched = vec![folder.to_vec()];
    touched.extend(made);
    persist(root, &data, journal, "sort into projects", &scope(&synced, touched.clone()))?;
    let last = LastSort { folder: folder.to_vec(), projects: placed };
    let mut warnings = Vec::new();
    let text = serde_yaml::to_string(&last).map_err(|e| e.to_string()).and_then(|text| write_atomic(&undo_file(root), text.as_bytes()).map_err(|e| e.to_string()));
    if let Err(e) = text {
        warnings.push(format!("The sort cannot be undone: {e}"));
    }
    Ok(finish(root, &data, false, Some(folder.to_vec()), warnings, scope(&synced, touched)))
}

pub fn can_undo_project_sort(root: &Path) -> bool {
    undo_file(root).is_file()
}

pub fn undo_project_sort(root: &Path) -> R<Mutation> {
    let _lock = StorageLock::acquire(root)?;
    let path = undo_file(root);
    let text = fs::read_to_string(&path).map_err(|e| io_err("read the last sort", &path, &e))?;
    let last: LastSort = serde_yaml::from_str(&text).map_err(|e| FmError::Internal { message: format!("{UNDO_FILENAME}: {e}") })?;
    // The undo file sits in the storage and can be edited, so its names pass the checks a request's would.
    let folder = resolve(root, &last.folder)?;
    for project in &last.projects {
        resolve(&folder, &[project.name.clone()])?;
        project.files.iter().try_for_each(|file| validate_component(file))?;
    }
    let (mut data, synced) = load_synced_at(root, &last.folder)?;
    let mut journal = Journal::new();
    let mut warnings = Vec::new();
    let mut emptied = Vec::new();
    for project in &last.projects {
        let dir = folder.join(&project.name);
        for file in &project.files {
            if !dir.join(file).is_file() {
                warnings.push(format!("{file} is no longer in {}", project.name));
                continue;
            }
            if let Err(e) = pin_into(root, &dir).and_then(|_pin| journal.rename(&dir.join(file), &folder.join(file))) {
                return Err(journal.abort("undo the sort", e));
            }
        }
        // A project renamed or removed since has nothing left to clear here.
        if dir.is_dir() {
            emptied.push((project.name.as_str(), dir));
        }
    }
    let mut touched = vec![last.folder.clone()];
    for (name, dir) in emptied {
        let others = fs::read_dir(&dir).map_err(|e| io_err("list folder", &dir, &e))?.flatten().any(|e| e.file_name() != DATA_DIR);
        if others {
            warnings.push(format!("{name} kept the files added after the sort"));
            continue;
        }
        let data_dir = dir.join(DATA_DIR);
        pin_links(root, &data_dir).and_then(|_pin| fs::remove_dir_all(&data_dir).map_err(|e| io_err("remove folder", &dir, &e)))?;
        pin_links(root, &dir).and_then(|_pin| fs::remove_dir(&dir).map_err(|e| io_err("remove folder", &dir, &e)))?;
        delete_key(&mut data, &last.folder, name);
        touched.push(child_rel(&last.folder, name));
    }
    persist(root, &data, journal, "undo the sort", &scope(&synced, touched.clone()))?;
    fs::remove_file(&path).map_err(|e| io_err("remove the last sort", &path, &e))?;
    Ok(finish(root, &data, false, Some(last.folder.clone()), warnings, scope(&synced, touched)))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use proptest::prelude::*;

    use super::*;
    use crate::test_support::{rel, storage, TempDir};

    const TREE: &str = "100.WORK:\n  type: NODE-L1\n  98.WORK: {type: REV}\n  01.Plain: {type: NODE-L2}\n";
    const REVIEW: &[&str] = &["100.WORK", "98.WORK"];

    fn ready(tag: &str) -> TempDir {
        let dir = storage(tag, &["998.Review", "100.WORK/98.WORK", "100.WORK/01.Plain"], TREE);
        for file in ["Alpha Beta Gamma v1.pdf", "Alpha Beta Gamma v2.pdf", "notes.md"] {
            fs::write(dir.path().join("100.WORK/98.WORK").join(file), "x").unwrap();
        }
        dir
    }

    fn plan() -> ProjectPlan {
        ProjectPlan { name: "PJ_Alpha-Beta-Gamma".into(), files: vec!["Alpha Beta Gamma v1.pdf".into(), "Alpha Beta Gamma v2.pdf".into()], owner: Some("Ana".into()), created: Some("25-10-29".into()) }
    }

    #[test]
    fn the_preview_moves_nothing_and_leaves_lone_files_out() {
        let dir = ready("pg-preview");
        let groups = preview_project_groups(dir.path(), &rel(REVIEW)).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].files.len(), 2);
        assert!(dir.path().join("100.WORK/98.WORK/notes.md").is_file());
        assert!(dir.path().join("100.WORK/98.WORK/Alpha Beta Gamma v1.pdf").is_file());
    }

    #[test]
    fn applying_makes_a_worknode_and_undo_puts_everything_back() {
        let dir = ready("pg-apply");
        apply_project_groups(dir.path(), &rel(REVIEW), &[plan()]).unwrap();
        let board = dir.path().join("100.WORK/98.WORK/PJ_Alpha-Beta-Gamma");
        assert!(board.join("Alpha Beta Gamma v2.pdf").is_file());
        let info = fs::read_to_string(board.join(DATA_DIR).join("info.json")).unwrap();
        assert!(info.contains("Ana") && info.contains("25-10-29"), "{info}");
        assert!(can_undo_project_sort(dir.path()));
        undo_project_sort(dir.path()).unwrap();
        assert!(!board.exists());
        assert!(dir.path().join("100.WORK/98.WORK/Alpha Beta Gamma v2.pdf").is_file());
        assert!(!can_undo_project_sort(dir.path()));
    }

    #[test]
    fn an_edited_undo_file_cannot_name_a_path_outside_the_storage() {
        let dir = ready("pg-undo-crafted");
        let review = dir.path().join("100.WORK").join("98.WORK");
        let before = crate::test_support::names(&review);
        for (folder, project, file) in [(r#"["..", "x"]"#, "PJ_A", "a.pdf"), (r#"["100.WORK", "98.WORK"]"#, "..", "a.pdf"), (r#"["100.WORK", "98.WORK"]"#, ".ant", "a.pdf"), (r#"["100.WORK", "98.WORK"]"#, "PJ_A", "../a.pdf")] {
            let text = format!(r#"{{"folder": {folder}, "projects": [{{"name": "{project}", "files": ["{file}"], "owner": null, "created": null}}]}}"#);
            fs::write(undo_file(dir.path()), text).unwrap();
            let err = undo_project_sort(dir.path()).unwrap_err();
            assert!(matches!(err, FmError::InvalidPath { .. } | FmError::InvalidName { .. }), "{folder} {project} {file}: {err:?}");
            assert!(can_undo_project_sort(dir.path()));
        }
        assert_eq!(crate::test_support::names(&review), before);
    }

    #[test]
    fn a_missing_file_rolls_the_whole_sort_back() {
        let dir = ready("pg-rollback");
        let mut bad = plan();
        bad.files.push("gone.pdf".into());
        assert!(apply_project_groups(dir.path(), &rel(REVIEW), &[bad]).is_err());
        assert!(dir.path().join("100.WORK/98.WORK/Alpha Beta Gamma v1.pdf").is_file());
    }

    #[test]
    fn only_folders_that_run_automations_are_sorted() {
        let dir = ready("pg-refuse");
        assert!(apply_project_groups(dir.path(), &rel(&["100.WORK", "01.Plain"]), &[plan()]).is_err());
        assert!(super::super::check_sort(dir.path(), &rel(&["100.WORK", "01.Plain"])).is_err());
    }

    // The folder the sort made, after the passes a refresh runs, and whether the undo then puts the files back.
    fn sorted_in(tag: &str, kind: &str, at: &str) -> String {
        let dir = storage(tag, &["100.WORK/01.A", &format!("100.WORK/{at}")], &format!("100.WORK:\n  type: NODE-L1\n  01.A: {{type: NODE-L2}}\n  {}: {kind}\n", at.split('/').next().unwrap()));
        let folder: Vec<String> = format!("100.WORK/{at}").split('/').map(str::to_string).collect();
        let here = join_rel(dir.path(), &folder);
        for file in &plan().files {
            fs::write(here.join(file), "x").unwrap();
        }
        apply_project_groups(dir.path(), &folder, &[plan()]).unwrap();
        crate::services::index::node_names::tidy(dir.path()).unwrap();
        let check = crate::services::tree::root_check::check_root(dir.path()).unwrap();
        assert!(!check.invalid.iter().any(|i| i.rel_parts.last().is_some_and(|n| n.contains("Alpha"))), "{check:?}");
        let made = crate::test_support::names(&here).into_iter().find(|n| n.starts_with("PJ")).unwrap();
        assert!(plan().files.iter().all(|f| here.join(&made).join(f).is_file()), "{made}");
        undo_project_sort(dir.path()).unwrap();
        assert!(plan().files.iter().all(|f| here.join(f).is_file()) && !here.join(&made).exists());
        made
    }

    #[test]
    fn every_folder_batch_mode_opens_on_sorts_and_undoes() {
        for (tag, kind, at) in [("pg-autom", "{type: WKB, flags: autom}", "PJ.182_Band"), ("pg-autom-sub", "{type: WKB, flags: autom}", "PJ.182_Band/takes"), ("pg-ss", "{type: SS-L1}", "SS.WORK"), ("pg-rec", "{type: REC-L1}", "REC.WORK")] {
            assert_eq!(sorted_in(tag, kind, at), "PJ_Alpha-Beta-Gamma", "{at}");
        }
        assert_eq!(sorted_in("pg-node", "{type: NODE-L2, flags: 'data,autom'}", "02.Data"), "PJ.001_Alpha-Beta-Gamma");
    }

    fn contents(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        let mut out = BTreeMap::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(at) = stack.pop() {
            for path in fs::read_dir(&at).unwrap().map(|e| e.unwrap().path()) {
                let key = path.strip_prefix(dir).unwrap().to_path_buf();
                if path.is_dir() {
                    out.insert(key, None);
                    stack.push(path);
                } else {
                    out.insert(key, Some(fs::read(&path).unwrap()));
                }
            }
        }
        out
    }

    // Few words and ids, so the preview finds projects to sort in most cases.
    fn file_name() -> impl Strategy<Value = String> {
        let words = prop::collection::vec(prop::sample::select(vec!["Alpha", "beta", "Gamma", "pool", "plans", "summer"]), 1..4);
        (words, prop::option::of(1040u32..1045), prop::option::of(2u32..4), prop::sample::select(vec!["pdf", "png", "docx"])).prop_map(|(words, id, copy, ext)| {
            format!("{}{}{}.{ext}", words.join(" "), id.map(|n| format!(" {n}")).unwrap_or_default(), copy.map(|n| format!(" ({n})")).unwrap_or_default())
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(16))]

        #[test]
        fn apply_then_undo_leaves_the_review_folder_as_it_was(files in prop::collection::btree_map(file_name(), prop::collection::vec(any::<u8>(), 0..64), 1..10)) {
            let dir = ready("pg-prop");
            let review = dir.path().join("100.WORK/98.WORK");
            for (name, bytes) in &files {
                fs::write(review.join(name), bytes).unwrap();
            }
            let before = contents(&review);
            let plans: Vec<ProjectPlan> = preview_project_groups(dir.path(), &rel(REVIEW)).unwrap().into_iter().map(|g| ProjectPlan { name: g.name, files: g.files, owner: g.owner, created: g.created }).collect();
            apply_project_groups(dir.path(), &rel(REVIEW), &plans).unwrap();
            undo_project_sort(dir.path()).unwrap();
            prop_assert_eq!(contents(&review), before);
        }
    }

    #[test]
    fn a_taken_name_gets_a_suffix() {
        let dir = ready("pg-free");
        dir.mkdir("100.WORK/98.WORK/PJ_Alpha-Beta-Gamma");
        apply_project_groups(dir.path(), &rel(REVIEW), &[plan()]).unwrap();
        assert!(dir.path().join("100.WORK/98.WORK/PJ_Alpha-Beta-Gamma-2/Alpha Beta Gamma v1.pdf").is_file());
    }
}
