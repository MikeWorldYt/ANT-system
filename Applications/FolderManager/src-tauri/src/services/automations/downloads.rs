// The automations on the system Downloads folder: it lives outside the storage, so its dictionary sits in the temp folder and the run renames and moves on disk without the storage's tree or lock.
use std::fs;
use std::path::{Path, PathBuf};

use std::collections::{BTreeMap, HashSet};

use super::chain::ApplyOutcome;
use super::dictionary::{compile, node_name, parse, parse_globals, render, Globals, DICTIONARY_FILE};
use super::node_path::{self, Made};
use super::plan::{check_targets, plan_with, project_of, Picks, PlannedFile};
use super::run_order::run_order;
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{io_err, pin_into, pin_links, resolve, validate_component, write_atomic};
use crate::services::mutations;

pub fn dictionary_path() -> PathBuf {
    std::env::temp_dir().join("ANT").join("automations").join("downloads").join(DICTIONARY_FILE)
}

pub fn read_text() -> R<String> {
    let path = dictionary_path();
    if !path.is_file() {
        return Ok(render("Downloads", &[]));
    }
    fs::read_to_string(&path).map_err(|e| io_err("read the dictionary", &path, &e))
}

pub fn write_text(text: &str) -> R<()> {
    let path = dictionary_path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| io_err("create the dictionary folder", dir, &e))?;
    }
    write_atomic(&path, text.as_bytes())
}

// Every folder below Downloads shares the one dictionary; `NODE.` headings are relative to a storage folder, so only `@/` ones reach a node from here.
fn entries(storage: &Path) -> R<(Vec<super::dictionary::Entry>, Globals)> {
    let path = dictionary_path();
    if !path.is_file() {
        return Ok((Vec::new(), Globals::default()));
    }
    let text = fs::read_to_string(&path).map_err(|e| io_err("read the dictionary", &path, &e))?;
    let globals = parse_globals(&text, &path)?;
    let mut entries = Vec::new();
    for mut entry in parse(&text).iter().map(|spec| compile(spec, &path)).collect::<R<Vec<_>>>()? {
        if node_name(&entry.folder).is_some() {
            continue;
        }
        // Downloads sits outside the storage, so a relative heading walks down from the storage root.
        if entry.folder.starts_with(node_path::ABS_PREFIX) || node_path::is_relative(&entry.folder) {
            let path = if node_path::is_relative(&entry.folder) { node_path::resolve_relative(storage, &[], &entry.folder)? } else { node_path::resolve(storage, &entry.folder)? };
            entry.group = path.is_some();
            if let Some(path) = path {
                (entry.node, entry.create) = (Some(path.rel), path.create);
            }
        }
        entries.push(entry);
    }
    Ok((entries, globals))
}

pub fn plan(storage: &Path, base: &Path, sub: &[String], only: &[String], picks: Picks) -> R<Vec<PlannedFile>> {
    resolve(base, sub)?;
    let (entries, globals) = entries(storage)?;
    plan_with(base, sub, only, picks, entries, &globals)
}

// Both folders are walked again from Downloads, since one can turn into a link between the plan and the move.
fn move_to(base: &Path, from: &Path, to: &Path) -> R<()> {
    // A change of case names the same file on Windows, so only another file blocks the move.
    let same = from.to_string_lossy().eq_ignore_ascii_case(&to.to_string_lossy());
    if to.exists() && !same {
        return Err(FmError::InvalidName { name: to.display().to_string(), reason: "a file with this name is already there".to_string() });
    }
    let _pins = [from, to].into_iter().filter_map(Path::parent).map(|dir| pin_into(base, dir)).collect::<R<Vec<_>>>()?;
    fs::rename(from, to).map_err(|e| io_err("move the file", from, &e))
}

// Renamed in Downloads first, then dropped into the node, which files it into its review folder and runs that folder's automations.
// Returns the folder the file landed in and its name there, which a review folder may pass on.
fn send_to_node(storage: &Path, (base, dir): (&Path, &Path), row: &PlannedFile, rows: &[PlannedFile], target: &[String], made: &mut Made) -> R<Option<(Vec<String>, String)>> {
    let target = if row.create { node_path::ensure(storage, target, project_of(rows, row).as_ref(), made)? } else { target.to_vec() };
    if row.name != row.file {
        move_to(base, &dir.join(&row.file), &dir.join(&row.name))?;
    }
    // Downloads and the storage often sit on different drives, where a move is a copy checked against the original; the original is then gone, not binned, since the file lives on in the storage.
    let remove = |p: &Path| remove_original(base, p);
    let outcome = mutations::drop_files(storage, &target, &[dir.join(&row.name)], false, &[], &remove)?;
    Ok(outcome.placed.into_iter().next().map(|p| (p.folder, p.name)))
}

// The copy into the storage can outlast the check, so the original's folders are walked again before it goes.
fn remove_original(base: &Path, path: &Path) -> Result<(), String> {
    let _pin = pin_links(base, path).map_err(|e| e.to_string())?;
    fs::remove_file(path).map_err(|e| e.to_string())
}

fn subfolder(row: &PlannedFile) -> Option<&str> {
    row.folder.as_deref().filter(|_| row.target.is_none()).or_else(|| row.sorted_into())
}

// Two groups given one name share its folder, so a name taken there is refused before any file moves.
fn check_rows(dir: &Path, rows: &[PlannedFile]) -> R<()> {
    let mut landing = HashSet::new();
    for row in rows {
        validate_component(&row.file)?;
        validate_component(&row.name)?;
        // A node target is a storage path, checked as parts when it is resolved; only a Downloads subfolder is one name.
        let Some(folder) = subfolder(row) else { continue };
        validate_component(folder)?;
        let dest = Path::new(folder).join(&row.name);
        if dir.join(&dest).exists() || !landing.insert(dest.to_string_lossy().to_lowercase()) {
            return Err(FmError::AlreadyExists { name: format!("{folder}/{}", row.name) });
        }
    }
    Ok(())
}

pub fn apply(storage: &Path, base: &Path, sub: &[String], rows: &[PlannedFile]) -> R<ApplyOutcome> {
    let dir = resolve(base, sub)?;
    check_rows(&dir, rows)?;
    check_targets(storage, rows)?;
    let renames = run_order(&dir, rows, |r| subfolder(r).is_some())?;
    let mut changed = 0;
    let mut made = Made::new();
    let mut landed: BTreeMap<Vec<String>, Vec<String>> = BTreeMap::new();
    for row in rows {
        let (Some(folder), None) = (subfolder(row), &row.target) else { continue };
        let target = dir.join(folder);
        pin_links(base, &target).and_then(|_pin| fs::create_dir_all(&target).map_err(|e| io_err("create the folder", &target, &e)))?;
        move_to(base, &dir.join(&row.file), &target.join(&row.name))?;
        changed += 1;
    }
    for row in rows {
        if let Some(target) = &row.target {
            if let Some((folder, name)) = send_to_node(storage, (base, &dir), row, rows, target, &mut made)? {
                landed.entry(folder).or_default().push(name);
            }
            changed += 1;
        }
    }
    for row in renames {
        move_to(base, &dir.join(&row.file), &dir.join(&row.name))?;
        changed += 1;
    }
    let mut chained = Vec::new();
    for (folder, names) in landed {
        chained.extend(super::chain::follow(storage, &folder, &names)?);
    }
    Ok(ApplyOutcome { changed, chained })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn renames_and_moves_stay_inside_downloads_and_never_overwrite() {
        let dir = TempDir::new("downloads-auto");
        fs::write(dir.path().join("a.txt"), "a").unwrap();
        fs::write(dir.path().join("b.txt"), "b").unwrap();
        fs::write(dir.path().join("c.txt"), "c").unwrap();
        let row = |file: &str, name: &str, folder: Option<&str>| PlannedFile { file: file.into(), name: name.into(), project: None, sure: false, folder: folder.map(str::to_string), target: None, create: false, entry: None, project_name: None };
        let storage = dir.path();
        assert_eq!(apply(storage, dir.path(), &[], &[row("a.txt", "A.txt", None), row("b.txt", "b.txt", Some("Docs"))]).unwrap().changed, 2);
        assert!(dir.path().join("A.txt").is_file() && dir.path().join("Docs/b.txt").is_file());
        assert!(apply(storage, dir.path(), &[], &[row("c.txt", "A.txt", None)]).is_err());
        assert!(apply(storage, dir.path(), &[], &[row("c.txt", "../x.txt", None)]).is_err());
        assert!(apply(storage, dir.path(), &["..".into()], &[]).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_subfolder_that_is_a_junction_takes_no_file_out_of_downloads() {
        let dir = TempDir::new("downloads-junction");
        let outside = TempDir::new("downloads-junction-outside");
        fs::write(dir.path().join("b.txt"), "b").unwrap();
        let link = dir.path().join("Docs");
        if !crate::test_support::junction(&link, outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        let row = PlannedFile { file: "b.txt".into(), name: "b.txt".into(), project: None, sure: false, folder: Some("Docs".into()), target: None, create: false, entry: None, project_name: None };
        let err = apply(dir.path(), dir.path(), &[], &[row]).unwrap_err();
        assert!(matches!(err, FmError::InvalidPath { .. }), "{err:?}");
        assert!(dir.path().join("b.txt").is_file());
        assert!(crate::test_support::names(outside.path()).is_empty());
        fs::remove_dir(&link).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn an_original_behind_a_link_is_not_removed_after_the_copy() {
        let dir = TempDir::new("downloads-original");
        let outside = TempDir::new("downloads-original-outside");
        fs::write(outside.path().join("a.txt"), "a").unwrap();
        fs::write(dir.path().join("b.txt"), "b").unwrap();
        assert!(remove_original(dir.path(), &dir.path().join("b.txt")).is_ok() && !dir.path().join("b.txt").exists());
        let link = dir.path().join("Docs");
        if !crate::test_support::junction(&link, outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        assert!(remove_original(dir.path(), &link.join("a.txt")).is_err());
        assert!(outside.path().join("a.txt").is_file());
        fs::remove_dir(&link).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_rename_inside_a_junction_folder_is_refused() {
        let dir = TempDir::new("downloads-rename-junction");
        let outside = TempDir::new("downloads-rename-junction-outside");
        fs::write(outside.path().join("a.txt"), "a").unwrap();
        let link = dir.path().join("Docs");
        if !crate::test_support::junction(&link, outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        assert!(matches!(move_to(dir.path(), &link.join("a.txt"), &link.join("b.txt")), Err(FmError::InvalidPath { .. })));
        assert_eq!(crate::test_support::names(outside.path()), ["a.txt"]);
        fs::remove_dir(&link).unwrap();
    }

    #[test]
    fn a_renamed_project_names_its_subfolder_and_a_shared_name_merges_or_refuses() {
        let dir = TempDir::new("downloads-project");
        for f in ["a.txt", "b.txt", "c.txt"] {
            fs::write(dir.path().join(f), f).unwrap();
        }
        let row = |file: &str, name: &str, project: &str| PlannedFile { file: file.into(), name: name.into(), project: Some(project.into()), sure: true, folder: None, target: None, create: false, entry: None, project_name: Some("My trip".into()) };
        assert!(apply(dir.path(), dir.path(), &[], &[row("a.txt", "x.txt", "PJ_A"), row("b.txt", "X.txt", "PJ_B")]).is_err());
        assert!(dir.path().join("a.txt").is_file() && !dir.path().join("My trip").exists());
        assert_eq!(apply(dir.path(), dir.path(), &[], &[row("a.txt", "a.txt", "PJ_A"), row("b.txt", "b.txt", "PJ_B")]).unwrap().changed, 2);
        assert!(dir.path().join("My trip/a.txt").is_file() && dir.path().join("My trip/b.txt").is_file());
        let bad = PlannedFile { project_name: Some("../x".into()), ..row("c.txt", "c.txt", "PJ_C") };
        assert!(apply(dir.path(), dir.path(), &[], &[bad]).is_err());
    }

    #[test]
    fn a_file_sent_to_a_node_leaves_downloads_for_its_review_folder() {
        let storage = crate::test_support::work("downloads-to-node");
        let downloads = TempDir::new("downloads-send");
        fs::write(downloads.path().join("3° SEMANA-2024.zip"), "z").unwrap();
        let row = PlannedFile { file: "3° SEMANA-2024.zip".into(), name: "24_3° T.zip".into(), project: None, sure: false, folder: Some("100.WORK/x".into()), target: Some(vec!["100.WORK".into()]), create: false, entry: None, project_name: None };
        assert_eq!(apply(storage.path(), downloads.path(), &[], &[row]).unwrap().changed, 1);
        assert!(!downloads.path().join("24_3° T.zip").exists());
    }
}
