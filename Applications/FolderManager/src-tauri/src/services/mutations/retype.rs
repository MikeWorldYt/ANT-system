// The type lives in the tree entry, while a worknode's status and owner travel in its own info.json.
use std::path::Path;

use serde_yaml::Value;

use super::add::mark_worknode;
use super::{editable_target, finish, scope, guard_frozen, load_synced_at, locate, parent_of, Mutation};
use crate::domain::tree_types::{type_base, type_level};
use crate::domain::config::{EditableType, WkbStatus, OWNER_KEYS};
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::StorageLock;
use crate::infra::storage::info::{field_of, read_info, write_info};
use crate::services::tree::depth;
use crate::services::tree::tree_store::{self, get_node, get_node_mut};

pub fn set_node_type(
    root: &Path,
    rel: &[String],
    base: EditableType,
    status: Option<WkbStatus>,
) -> R<Mutation> {
    let _lock = StorageLock::acquire(root)?;
    // Entries kept from a higher limit stay in ant.db, so the level itself is checked.
    if rel.len() > depth::limit(root)? {
        return Err(FmError::DepthLimit);
    }
    let (mut data, synced) = load_synced_at(root, parent_of(rel))?;
    let target = locate(root, &data, rel)?;
    guard_frozen(rel, &target.node_type)?;
    let base_name = base.as_str();
    let new_type = match type_level(&target.node_type) {
        Some(level) => format!("{base_name}-{level}"),
        None => base_name.to_string(),
    };
    let node = get_node_mut(&mut data, rel)
        .ok_or_else(|| FmError::NotFound { rel_parts: rel.to_vec() })?;
    node.insert("type".into(), new_type.into());
    let worknode = matches!(base, EditableType::Wkb);
    match (base, status) {
        (EditableType::Wkb, Some(s)) => {
            node.insert("status".into(), s.as_str().into());
        }
        (EditableType::Wkb, None) => {}
        _ => {
            node.remove("status");
        }
    }
    let status_now = node.get("status").and_then(Value::as_str).map(str::to_string);
    let mut warnings = Vec::new();
    if worknode && !target.ghost {
        let breadcrumb = parent_of(rel).last().map_or("", String::as_str);
        if let Err(e) = mark_worknode(&target.abs, breadcrumb, status_now.as_deref().unwrap_or("in-progress")) {
            warnings.push(format!("Could not set up the info file: {e}"));
        }
    }
    tree_store::save(root, &data)?;
    Ok(finish(root, &data, false, Some(rel.to_vec()), warnings, scope(&synced, vec![rel.to_vec()])))
}

// A comma ends an owner, as it ends a tag; one owner stays a plain string, as older info files hold it, several become a list like the tags.
fn owners_value(raw: &str) -> Option<Value> {
    let mut owners: Vec<String> = Vec::new();
    for owner in raw.split(',') {
        let owner: String = owner.trim().chars().filter(|c| !c.is_control()).take(100).collect();
        if !owner.is_empty() && !owners.iter().any(|o| o.eq_ignore_ascii_case(&owner)) {
            owners.push(owner);
        }
    }
    match owners.len() {
        0 => None,
        1 => owners.pop().map(Value::String),
        _ => Some(Value::Sequence(owners.into_iter().map(Value::String).collect())),
    }
}

// Status and owner live in the folder's info.json; a value that is missing there is written as "unknown".
pub fn set_details(root: &Path, rel: &[String], status: Option<WkbStatus>, owner: Option<&str>) -> R<Mutation> {
    let _lock = StorageLock::acquire(root)?;
    let (data, synced) = load_synced_at(root, parent_of(rel))?;
    let target = editable_target(root, &data, rel, "edit")?;
    if type_base(&target.node_type) != "WKB" {
        return Err(FmError::InvalidPath { rel_parts: rel.to_vec(), reason: "only worknodes have status and owner".to_string() });
    }
    let current = read_info(&target.abs);
    let kept = |keys: &[&str]| current.as_ref().and_then(|i| field_of(i, keys)).map(str::to_string);
    let yaml_status = get_node(&data, rel).and_then(|n| n.get("status")).and_then(Value::as_str).map(str::to_string);
    let status = status
        .map(|s| s.as_str().to_string())
        .or_else(|| kept(&["status"]))
        .or(yaml_status)
        .unwrap_or_else(|| "unknown".to_string());
    let mut updates: Vec<(&[&str], &str, Option<Value>)> = vec![(&["status"], "status", Some(status.into()))];
    // No owner given keeps the stored one untouched, so a list is never flattened into one string.
    match owner.and_then(owners_value) {
        Some(owners) => updates.push((&OWNER_KEYS, "owner", Some(owners))),
        None if kept(&OWNER_KEYS).is_none() => updates.push((&OWNER_KEYS, "owner", Some("unknown".into()))),
        None => {}
    }
    write_info(&target.abs, &updates)?;
    tree_store::save(root, &data)?;
    Ok(finish(root, &data, false, Some(rel.to_vec()), Vec::new(), scope(&synced, vec![rel.to_vec()])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    #[test]
    fn details_go_to_info_json_and_default_to_the_yaml_status_then_unknown() {
        let dir = academic("details");
        let p = rel(&["100.ACADEMIC", "02.Bio"]);
        assert!(set_details(dir.path(), &p, None, Some("Ana")).is_err(), "not a worknode yet");
        set_node_type(dir.path(), &p, EditableType::Wkb, Some(WkbStatus::Hold)).unwrap();
        let m = set_details(dir.path(), &p, None, Some(" Ana ")).unwrap();
        let info = std::fs::read_to_string(dir.path().join("100.ACADEMIC/02.Bio/.ant/info.json")).unwrap();
        assert!(info.contains("\"status\": \"hold\"") && info.contains("\"owner\": \"Ana\""), "{info}");
        assert_eq!(m.select, Some(p.clone()));
        set_details(dir.path(), &p, Some(WkbStatus::Done), Some("  ")).unwrap();
        let info = std::fs::read_to_string(dir.path().join("100.ACADEMIC/02.Bio/.ant/info.json")).unwrap();
        assert!(info.contains("\"status\": \"done\"") && info.contains("\"owner\": \"Ana\""), "{info}");
    }

    #[test]
    fn several_owners_are_kept_as_a_list_and_a_status_change_leaves_them() {
        let dir = academic("owners");
        let p = rel(&["100.ACADEMIC", "02.Bio"]);
        let info = || std::fs::read_to_string(dir.path().join("100.ACADEMIC/02.Bio/.ant/info.json")).unwrap();
        set_node_type(dir.path(), &p, EditableType::Wkb, Some(WkbStatus::Hold)).unwrap();
        set_details(dir.path(), &p, None, Some(" Ana, Bo Studio,ana, ")).unwrap();
        assert!(info().contains("\"owner\": [\"Ana\", \"Bo Studio\"]"), "{}", info());
        set_details(dir.path(), &p, Some(WkbStatus::Done), None).unwrap();
        assert!(info().contains("\"owner\": [\"Ana\", \"Bo Studio\"]") && info().contains("\"status\": \"done\""), "{}", info());
        set_details(dir.path(), &p, None, Some("Bo Studio")).unwrap();
        assert!(info().contains("\"owner\": \"Bo Studio\""), "{}", info());
    }

    #[test]
    fn details_of_an_untracked_worknode_create_info_json_without_a_tree_entry() {
        let dir = storage("untracked-details", &["100.A/01.B/01.C/PJ.013_Logo"], "100.A:
  type: NODE-L1
  01.B:
    type: NODE-L2
    01.C: {type: NODE-L3}
");
        let p = rel(&["100.A", "01.B", "01.C", "PJ.013_Logo"]);
        synced_yaml(dir.path());
        let m = set_details(dir.path(), &p, Some(WkbStatus::Done), Some("Ana")).unwrap();
        let info = std::fs::read_to_string(dir.path().join("100.A/01.B/01.C/PJ.013_Logo/.ant/info.json")).unwrap();
        assert!(info.contains("\"status\": \"done\"") && info.contains("\"owner\": \"Ana\""), "{info}");
        assert!(get_node(&yaml(dir.path()), &p).is_none());
        let level = m.levels.iter().find(|l| l.parent == parent_of(&p)).unwrap();
        assert_eq!(level.children.iter().find(|n| n.name == "PJ.013_Logo").unwrap().status, Some(WkbStatus::Done));
        crate::services::mutations::set_important(dir.path(), &p, true).unwrap();
        crate::services::mutations::set_favorite(dir.path(), &p, true).unwrap();
        assert!(get_node(&yaml(dir.path()), &p).is_none());
    }

    #[test]
    fn set_node_type_keeps_level_and_manages_status() {
        let dir = academic("retype");
        let p = rel(&["100.ACADEMIC", "02.Bio"]);
        set_node_type(dir.path(), &p, EditableType::Wkb, Some(WkbStatus::ForReview)).unwrap();
        assert_eq!(yaml_type(dir.path(), &["100.ACADEMIC", "02.Bio"]), "WKB-L2");
        let status = |d: &Path| {
            get_node(&yaml(d), &p).unwrap().get("status").and_then(Value::as_str).map(str::to_string)
        };
        assert_eq!(status(dir.path()).as_deref(), Some("for-review"));
        set_node_type(dir.path(), &p, EditableType::Wkb, None).unwrap();
        assert_eq!(status(dir.path()).as_deref(), Some("for-review"));
        set_node_type(dir.path(), &p, EditableType::Node, Some(WkbStatus::Done)).unwrap();
        assert_eq!(yaml_type(dir.path(), &["100.ACADEMIC", "02.Bio"]), "NODE-L2");
        assert_eq!(status(dir.path()), None);
    }

    #[test]
    fn changing_to_a_worknode_gives_the_default_info_without_overwriting_it() {
        let dir = academic("retype-info");
        let p = rel(&["100.ACADEMIC", "02.Bio"]);
        set_node_type(dir.path(), &p, EditableType::Wkb, None).unwrap();
        let info = std::fs::read_to_string(dir.path().join("100.ACADEMIC/02.Bio/.ant/info.json")).unwrap();
        assert!(info.contains("\"status\": \"in-progress\"") && info.contains("\"owner\": \"unknown\""), "{info}");
        set_details(dir.path(), &p, Some(WkbStatus::Done), Some("Ana")).unwrap();
        set_node_type(dir.path(), &p, EditableType::Wkb, None).unwrap();
        let info = std::fs::read_to_string(dir.path().join("100.ACADEMIC/02.Bio/.ant/info.json")).unwrap();
        assert!(info.contains("\"status\": \"done\"") && info.contains("\"owner\": \"Ana\""), "{info}");
    }

    #[test]
    fn a_raised_depth_limit_lets_the_next_level_be_retyped() {
        let dir = academic("retype-deeper");
        dir.mkdir("100.ACADEMIC/01.Math/01.Algebra/01.Rings");
        let p = rel(&["100.ACADEMIC", "01.Math", "01.Algebra", "01.Rings"]);
        assert!(matches!(set_node_type(dir.path(), &p, EditableType::Wkb, None), Err(FmError::DepthLimit)));
        let mut store = crate::infra::storage::db::Store::open_or_create(dir.path()).unwrap();
        store.set_setting(depth::DEPTH_KEY, "4").unwrap();
        set_node_type(dir.path(), &p, EditableType::Wkb, Some(WkbStatus::Hold)).unwrap();
        assert_eq!(yaml_type(dir.path(), &["100.ACADEMIC", "01.Math", "01.Algebra", "01.Rings"]), "WKB-L4");
        store.set_setting(depth::DEPTH_KEY, "3").unwrap();
        assert!(matches!(set_node_type(dir.path(), &p, EditableType::Node, None), Err(FmError::DepthLimit)));
    }

    #[test]
    fn set_node_type_allows_ghosts_but_not_locked_or_reserved() {
        let dir = academic("retype-refuse");
        let ghost = rel(&["100.ACADEMIC", "03.Ghost"]);
        set_node_type(dir.path(), &ghost, EditableType::Node, None).unwrap();
        assert_eq!(yaml_type(dir.path(), &["100.ACADEMIC", "03.Ghost"]), "NODE-L2");
        let locked = set_node_type(dir.path(), &rel(&["100.ACADEMIC", "01.Math", "90.Math"]), EditableType::Node, None);
        assert!(matches!(locked, Err(FmError::Locked { .. })));
        let reserved = set_node_type(dir.path(), &rel(&["999.Settings"]), EditableType::Node, None);
        assert!(matches!(reserved, Err(FmError::Reserved { .. })));
    }
}
