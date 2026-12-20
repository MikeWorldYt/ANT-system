// Hidden folders keep their place in the storage; these mutations set the flag and list the folders a level holds.
use std::path::Path;

use serde::Serialize;
use serde_yaml::Mapping;

use super::{editable_target, finish, scope, load_synced_at, parent_of, Mutation};
use crate::infra::footprint_file;
use crate::domain::config::{FOOTPRINT_FILENAME, HIDDEN_FLAG, LINK_HIDDEN_FILENAME};
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::StorageLock;
use crate::infra::link_list;
use crate::services::tree::review_links;
use crate::services::tree::tree_node::{is_reserved, managed_children, TreeNode};
use crate::services::tree::tree_store::{self, get_node_mut, get_type, is_locked_type, set_flag};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HiddenChoice {
    pub node: TreeNode,
    pub hidden: bool,
    pub fixed: bool,
}

pub fn set_hidden(root: &Path, rel: &[String], on: bool, recursive: bool) -> R<Mutation> {
    let _lock = StorageLock::acquire(root)?;
    let (mut data, synced) = load_synced_at(root, parent_of(rel))?;
    let target = editable_target(root, &data, rel, "hide")?;
    if rel.len() < 2 {
        return Err(FmError::InvalidPath { rel_parts: rel.to_vec(), reason: "root folders cannot be hidden".to_string() });
    }
    let node = get_node_mut(&mut data, rel).ok_or_else(|| FmError::NotFound { rel_parts: rel.to_vec() })?;
    set_flag(node, HIDDEN_FLAG, on);
    tree_store::save(root, &data)?;
    let warnings = mirror(&target.abs, on, recursive);
    Ok(finish(root, &data, true, parent_selection(rel), warnings, scope(&synced, vec![rel.to_vec()])))
}

// Every folder a level holds, with whether it is hidden, so the manage dialog can show them all.
pub fn hidden_choices(root: &Path, parent: &[String]) -> R<Vec<HiddenChoice>> {
    let data = tree_store::load_level(root, parent)?;
    Ok(managed_children(root, &data, parent)?
        .into_iter()
        .map(|node| {
            let hidden = node.flags.iter().any(|f| f == HIDDEN_FLAG);
            let fixed = is_fixed(&data, &node.rel_parts);
            HiddenChoice { node, hidden, fixed }
        })
        .collect())
}

fn is_fixed(data: &Mapping, rel: &[String]) -> bool {
    is_reserved(rel) || is_locked_type(&get_type(data, rel))
}

// The folder's dragpath.json and its OS hidden mark follow the database; a failure is reported, the database change stands.
fn mirror(folder: &Path, on: bool, recursive: bool) -> Vec<String> {
    let mut warnings = Vec::new();
    if let Err(e) = footprint_file::mirror_hidden(folder, on) {
        warnings.push(format!("Could not update {FOOTPRINT_FILENAME}: {e}"));
    }
    if let Err(e) = crate::platform::hidden::set(folder, on, recursive) {
        warnings.push(format!("Could not {} the OS hidden mark of {}: {e}", if on { "set" } else { "clear" }, folder.display()));
    }
    warnings
}

// After a hide the view stays on the folder the hidden one sat in, since the hidden folder is no longer listed.
fn parent_selection(rel: &[String]) -> Option<Vec<String>> {
    let parent = parent_of(rel);
    (!parent.is_empty()).then(|| parent.to_vec())
}

// Hidden review links are listed in the app's data folder like starred ones, so the owner folder is never touched.
pub fn set_link_hidden(root: &Path, rel: &[String], on: bool) -> R<Mutation> {
    let _lock = StorageLock::acquire(root)?;
    let (data, synced) = load_synced_at(root, parent_of(rel))?;
    let link = match rel {
        [_, link] if review_links::linked_owner(root, &data, rel)?.is_some() => link,
        _ => return Err(FmError::InvalidPath { rel_parts: rel.to_vec(), reason: "only review links can be hidden".to_string() }),
    };
    link_list::set(root, LINK_HIDDEN_FILENAME, link, on)?;
    Ok(finish(root, &data, false, Some(rel.to_vec()), Vec::new(), scope(&synced, vec![rel.to_vec()])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::tree_types::flags_in;
    use crate::domain::model::Copies;
    use crate::test_support::*;

    fn listed_under_root_child(dir: &Path) -> Vec<String> {
        let tree = crate::services::snapshot::snapshot(dir, Copies::Tail).unwrap();
        tree.nodes[0].children.as_ref().unwrap().iter().map(|n| n.name.clone()).collect()
    }

    #[test]
    fn a_hidden_folder_leaves_the_tree_and_comes_back_when_shown() {
        let dir = academic("hidden-node");
        let bio = rel(&["100.ACADEMIC", "02.Bio"]);
        set_hidden(dir.path(), &bio, true, false).unwrap();
        assert!(!listed_under_root_child(dir.path()).contains(&"02.Bio".to_string()));
        assert!(dir.path().join("100.ACADEMIC/02.Bio").is_dir());
        set_hidden(dir.path(), &bio, false, false).unwrap();
        assert!(listed_under_root_child(dir.path()).contains(&"02.Bio".to_string()));
    }

    #[test]
    fn the_hidden_key_in_dragpath_follows_the_database() {
        let dir = academic("hidden-dragpath");
        dir.mkdir("100.ACADEMIC/02.Bio/.ant");
        let file = dir.path().join("100.ACADEMIC/02.Bio/.ant/dragpath.json");
        std::fs::write(&file, "{\"id\": \"bio-1\"}\n").unwrap();
        let bio = rel(&["100.ACADEMIC", "02.Bio"]);
        set_hidden(dir.path(), &bio, true, false).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().contains("\"hidden\": true"));
        set_hidden(dir.path(), &bio, false, false).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("hidden") && text.contains("bio-1"), "{text}");
    }

    fn os_hidden_of(dir: &TempDir, rel: &str) -> bool {
        let path = dir.path().join(rel);
        crate::platform::hidden::is_hidden(&path, &std::fs::metadata(&path).unwrap())
    }

    #[test]
    fn the_os_mark_follows_hide_and_show_from_both_mutations() {
        let dir = academic("hidden-attr");
        let bio = rel(&["100.ACADEMIC", "02.Bio"]);
        let m = set_hidden(dir.path(), &bio, true, false).unwrap();
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);
        assert!(os_hidden_of(&dir, "100.ACADEMIC/02.Bio"));
        // An OS-hidden folder still shows in the manage list, so it can be shown again.
        let choices = hidden_choices(dir.path(), &rel(&["100.ACADEMIC"])).unwrap();
        assert!(choices.iter().any(|c| c.node.name == "02.Bio" && c.hidden));
        set_hidden(dir.path(), &bio, false, false).unwrap();
        assert!(!os_hidden_of(&dir, "100.ACADEMIC/02.Bio"));
        set_hidden(dir.path(), &rel(&["100.ACADEMIC", "02.Bio"]), true, false).unwrap();
        assert!(os_hidden_of(&dir, "100.ACADEMIC/02.Bio") && !os_hidden_of(&dir, "100.ACADEMIC/01.Math"));
        set_hidden(dir.path(), &rel(&["100.ACADEMIC", "02.Bio"]), false, false).unwrap();
        assert!(!os_hidden_of(&dir, "100.ACADEMIC/02.Bio"));
    }

    #[test]
    fn recursive_marks_the_descendants_while_the_app_list_records_only_the_node() {
        let dir = academic("hidden-recursive");
        std::fs::write(dir.path().join("100.ACADEMIC/01.Math/notes.txt"), "x").unwrap();
        let math = rel(&["100.ACADEMIC", "01.Math"]);
        set_hidden(dir.path(), &math, true, true).unwrap();
        assert!(os_hidden_of(&dir, "100.ACADEMIC/01.Math") && os_hidden_of(&dir, "100.ACADEMIC/01.Math/01.Algebra") && os_hidden_of(&dir, "100.ACADEMIC/01.Math/notes.txt"));
        let data = tree_store::load(dir.path()).unwrap();
        assert!(!flags_in(tree_store::get_node(&data, &rel(&["100.ACADEMIC", "01.Math", "01.Algebra"])).unwrap()).iter().any(|f| f == HIDDEN_FLAG));
        set_hidden(dir.path(), &math, false, true).unwrap();
        assert!(!os_hidden_of(&dir, "100.ACADEMIC/01.Math/01.Algebra") && !os_hidden_of(&dir, "100.ACADEMIC/01.Math/notes.txt"));
    }

    #[test]
    fn a_mark_set_outside_the_app_is_left_alone_until_the_node_is_hidden_or_shown() {
        let dir = academic("hidden-attr-reconcile");
        let bio = rel(&["100.ACADEMIC", "02.Bio"]);
        crate::platform::hidden::set(&dir.path().join("100.ACADEMIC/02.Bio"), true, false).unwrap();
        assert!(listed_under_root_child(dir.path()).contains(&"02.Bio".to_string()));
        set_hidden(dir.path(), &bio, false, false).unwrap();
        assert!(!os_hidden_of(&dir, "100.ACADEMIC/02.Bio"));
    }

    #[test]
    fn the_manage_list_marks_hidden_folders_and_leaves_reserved_ones_alone() {
        let dir = academic("hidden-choices");
        set_hidden(dir.path(), &rel(&["100.ACADEMIC", "02.Bio"]), true, false).unwrap();
        let choices = hidden_choices(dir.path(), &rel(&["100.ACADEMIC"])).unwrap();
        let bio = choices.iter().find(|c| c.node.name == "02.Bio").unwrap();
        assert!(bio.hidden && !bio.fixed);
        let math = choices.iter().find(|c| c.node.name == "01.Math").unwrap();
        assert!(!math.hidden);
        set_hidden(dir.path(), &rel(&["100.ACADEMIC", "02.Bio"]), false, false).unwrap();
        assert!(hidden_choices(dir.path(), &rel(&["100.ACADEMIC"])).unwrap().iter().all(|c| !c.hidden));
    }

    #[test]
    fn a_review_link_is_listed_in_the_link_hidden_file_until_shown_again() {
        let dir = storage("link-hidden", &["998.Review", "100.A/98.A"], "100.A: {type: NODE-L1}\n");
        std::fs::write(dir.path().join("998.Review/100.A.lnk"), "").unwrap();
        let link = rel(&["998.Review", "100.A"]);
        set_link_hidden(dir.path(), &link, true).unwrap();
        assert_eq!(crate::infra::link_list::read(dir.path(), LINK_HIDDEN_FILENAME).unwrap(), ["100.A"]);
        set_link_hidden(dir.path(), &link, false).unwrap();
        assert!(crate::infra::link_list::read(dir.path(), LINK_HIDDEN_FILENAME).unwrap().is_empty());
    }

    #[test]
    fn only_review_links_can_be_hidden() {
        let dir = academic("link-hidden-folder");
        assert!(set_link_hidden(dir.path(), &rel(&["100.ACADEMIC", "02.Bio"]), true).is_err());
    }
}
