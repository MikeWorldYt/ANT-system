// A rename keeps the fixed id prefix and carries the linked RES./REV. folders along with the node.
use std::path::Path;

use serde_yaml::{Mapping, Value};

use super::{child_rel, editable_target, ensure_free, finish, load_synced_at, persist, scope, split, subtrees, Mutation};
use crate::domain::names::{shape, compose_name, editable_part, is_legacy_support, name_parts, sanitize_train_case, sanitize_upper};
use crate::infra::scan::visible_folders;
use crate::domain::tree_types::type_base;
use crate::domain::config::{MEDIA_NODES, SUPPORT_NODES};
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{join_rel, pin_into, same_name, validate_component, Journal, StorageLock};
use crate::services::tree::tree_store::{self, get_node, get_node_mut, rename_key};

pub fn rename_node(root: &Path, rel: &[String], new_editable: &str) -> R<Mutation> {
    let _lock = StorageLock::acquire(root)?;
    // The node's own level is synced too, so a linked folder made outside the app is renamed with it.
    let (mut data, synced) = load_synced_at(root, rel)?;
    let target = editable_target(root, &data, rel, "rename")?;
    let (old_name, parent) = split(rel)?;
    let worknode = type_base(&target.node_type) == "WKB";
    let editable =
        if parent.is_empty() { sanitize_upper(new_editable) } else { sanitize_train_case(new_editable) };
    if editable.is_empty() && !worknode {
        return Err(FmError::InvalidName {
            name: new_editable.to_string(),
            reason: "name cannot be empty".to_string(),
        });
    }
    // Legacy workboard names keep the old split until the migration rewrites them.
    let new_name = if worknode && shape::is_legacy_workboard(old_name) {
        let (fixed, _) = name_parts(old_name, worknode);
        compose_name(&fixed, &editable, worknode)
    } else {
        let fixed = match worknode.then(|| shape::split_workboard(old_name)).flatten() {
            Some(s) => s.fixed,
            None => shape::split_node(old_name).fixed,
        };
        if !editable.is_empty() {
            shape::validate_editable(&editable)?;
        }
        shape::compose(&shape::NameShape { fixed, editable: editable.clone() })
    };
    validate_component(&new_name)?;
    let new_rel = child_rel(parent, &new_name);
    let before = subtrees(&data, &[rel.to_vec()]);
    if new_name == *old_name {
        if synced.any() {
            tree_store::save(root, &data)?;
        }
        let m = finish(root, &data, false, Some(new_rel.clone()), Vec::new(), scope(&synced, vec![new_rel]));
        return Ok(m.replacing(before));
    }
    let parent_abs = join_rel(root, parent);
    ensure_free(&parent_abs, get_node(&data, parent), &new_name, &[old_name.as_str()])?;

    let new_abs = parent_abs.join(&new_name);
    let mut journal = Journal::new();
    journal.rename_in(root, &target.abs, &new_abs)?;
    rename_key(&mut data, parent, old_name, &new_name);
    // The renamed node and the folders above it stay held while its linked folders follow, so none is swapped for a link meanwhile.
    let held = match pin_into(root, &new_abs) {
        Ok(pin) => pin,
        Err(e) => return Err(journal.abort("rename", e)),
    };
    let mut warnings = cascade_linked(&mut journal, &mut data, &new_abs, &new_rel, old_name, &new_name);
    drop(held);
    if let Some(node) = get_node_mut(&mut data, &new_rel) {
        if type_base(node.get("type").and_then(Value::as_str).unwrap_or("")) != "WKB" {
            node.remove("status");
        }
    }
    persist(root, &data, journal, "rename", &scope(&synced, vec![rel.to_vec(), new_rel.clone()]))?;
    warnings.extend(crate::services::automations::dictionary::rename_node_refs(root, parent, editable_part(old_name), editable_part(&new_name)));
    let m = finish(root, &data, false, Some(new_rel.clone()), warnings, scope(&synced, vec![rel.to_vec(), new_rel]));
    Ok(m.replacing(before))
}

// Linked folders follow best-effort: a clash or failure becomes a warning and its tree key stays.
pub(super) fn cascade_linked(
    journal: &mut Journal,
    data: &mut Mapping,
    node_abs: &Path,
    node_rel: &[String],
    old_name: &str,
    new_name: &str,
) -> Vec<String> {
    let (old_ed, new_ed) = (editable_part(old_name), editable_part(new_name));
    if old_ed == new_ed {
        return Vec::new();
    }
    let existing = match visible_folders(node_abs) {
        Ok(names) => names,
        Err(e) => return vec![format!("Linked folders not renamed: {e}")],
    };
    let mut warnings = Vec::new();
    let linked = SUPPORT_NODES.iter().filter(|(_, _, kind)| *kind != "TPL").map(|(word, legacy, _)| (word, legacy)).chain(MEDIA_NODES.iter().map(|(word, _, _)| (word, word)));
    for (word, legacy) in linked {
        let Some(child_old) = existing.iter().find(|n| same_name(n, &format!("{word}{old_ed}")) || same_name(n, &format!("{legacy}{old_ed}"))) else { continue };
        // A folder still on its numeric id keeps it until the upgrade renames it.
        let prefix = if is_legacy_support(child_old) { legacy } else { word };
        let child_new = format!("{prefix}{new_ed}");
        let renamed = ensure_free(node_abs, get_node(data, node_rel), &child_new, &[child_old.as_str()])
            .and_then(|_| journal.rename_in(node_abs, &node_abs.join(child_old), &node_abs.join(&child_new)));
        match renamed {
            Ok(()) => {
                rename_key(data, node_rel, child_old, &child_new);
            }
            Err(e) => warnings.push(format!("Could not rename {child_old}: {e}")),
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    #[test]
    fn rename_moves_folder_yaml_and_linked_children() {
        let dir = academic("rename-ok");
        let m = rename_node(dir.path(), &rel(&["100.ACADEMIC", "01.Math"]), "  linear algebra ").unwrap();
        assert_eq!(m.select, Some(rel(&["100.ACADEMIC", "01.Linear-algebra"])));
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);
        let node = dir.path().join("100.ACADEMIC/01.Linear-algebra");
        assert_eq!(names(&node), ["01.Algebra", "90.Linear-algebra", "98.Linear-algebra"]);
        assert!(!dir.path().join("100.ACADEMIC/01.Math").exists());
        let p = ["100.ACADEMIC", "01.Linear-algebra"];
        assert_eq!(yaml_type(dir.path(), &p), "NODE-L2");
        assert_eq!(yaml_type(dir.path(), &[p[0], p[1], "98.Linear-algebra"]), "REV-L2");
        assert_eq!(yaml_type(dir.path(), &[p[0], p[1], "90.Linear-algebra"]), "RES");
        assert_eq!(yaml_type(dir.path(), &[p[0], p[1], "01.Algebra"]), "NODE-L3");
        let data = yaml(dir.path());
        assert!(get_node(&data, &rel(&["100.ACADEMIC", "01.Math"])).is_none());
        assert!(get_node(&data, &rel(&p)).unwrap().get("status").is_none());
    }

    #[test]
    fn rename_carries_the_word_prefixed_review_and_resources_along() {
        let dir = storage(
            "rename-words",
            &["100.A/01.Math/REV.Math", "100.A/01.Math/RES.Math", "100.A/01.Math/TPL.Math"],
            "100.A:
  type: NODE-L1
  01.Math:
    type: NODE-L2
    REV.Math: {type: REV-L2}
    RES.Math: {type: RES}
    TPL.Math: {type: TPL}
",
        );
        let m = rename_node(dir.path(), &rel(&["100.A", "01.Math"]), "physics").unwrap();
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);
        assert_eq!(names(&dir.path().join("100.A/01.Physics")), ["RES.Physics", "REV.Physics", "TPL.Math"]);
        assert_eq!(yaml_type(dir.path(), &["100.A", "01.Physics", "REV.Physics"]), "REV-L2");
        assert_eq!(yaml_type(dir.path(), &["100.A", "01.Physics", "RES.Physics"]), "RES");
    }

    #[test]
    fn rename_at_root_level_uppercases_and_keeps_prefix() {
        let dir = academic("rename-root");
        let m = rename_node(dir.path(), &rel(&["100.ACADEMIC"]), "school work").unwrap();
        assert_eq!(m.select, Some(rel(&["100.SCHOOL-WORK"])));
        assert!(dir.path().join("100.SCHOOL-WORK/01.Math").is_dir());
        assert_eq!(yaml_type(dir.path(), &["100.SCHOOL-WORK", "01.Math"]), "NODE-L2");
    }

    #[test]
    fn rename_refuses_case_insensitive_collisions_on_disk_and_in_yaml() {
        let dir = academic("rename-clash");
        dir.mkdir("100.ACADEMIC/02.math");
        let p = rel(&["100.ACADEMIC", "02.Bio"]);
        assert!(matches!(rename_node(dir.path(), &p, "Math"), Err(FmError::AlreadyExists { .. })));
        assert!(matches!(rename_node(dir.path(), &p, "gone"), Err(FmError::AlreadyExists { .. })));
        assert!(dir.path().join("100.ACADEMIC/02.Bio").is_dir());
        assert_eq!(yaml_type(dir.path(), &["100.ACADEMIC", "02.Bio"]), "NODE-L2");
    }

    #[test]
    fn rename_allows_a_case_only_change() {
        let dir = storage("rename-case", &["100.ACADEMIC/01.math"], "100.ACADEMIC:\n  01.math: {type: NODE-L2}\n");
        let m = rename_node(dir.path(), &rel(&["100.ACADEMIC", "01.math"]), "Math").unwrap();
        assert_eq!(m.select, Some(rel(&["100.ACADEMIC", "01.Math"])));
        assert_eq!(names(&dir.path().join("100.ACADEMIC")), ["01.Math"]);
        assert_eq!(yaml_type(dir.path(), &["100.ACADEMIC", "01.Math"]), "NODE-L2");
        assert!(get_node(&yaml(dir.path()), &rel(&["100.ACADEMIC", "01.math"])).is_none());
    }

    #[test]
    fn rename_refuses_ghosts_reserved_locked_and_bad_names() {
        let dir = academic("rename-refuse");
        let ghost = rename_node(dir.path(), &rel(&["100.ACADEMIC", "03.Ghost"]), "X");
        assert!(matches!(ghost, Err(FmError::GhostNotAllowed { .. })));
        dir.mkdir("998.Review");
        for reserved in ["999.Settings", "998.Review"] {
            let err = rename_node(dir.path(), &rel(&[reserved]), "X");
            assert!(matches!(err, Err(FmError::Reserved { .. })), "{reserved}: {err:?}");
        }
        let locked = rename_node(dir.path(), &rel(&["100.ACADEMIC", "01.Math", "98.Math"]), "X");
        assert!(matches!(locked, Err(FmError::Locked { .. })));
        let up = rename_node(dir.path(), &rel(&["100.ACADEMIC", "..", "100.ACADEMIC"]), "X");
        assert!(matches!(up, Err(FmError::InvalidPath { .. })));
        let p = rel(&["100.ACADEMIC", "02.Bio"]);
        assert!(matches!(rename_node(dir.path(), &p, ".."), Err(FmError::InvalidName { .. })));
        assert!(matches!(rename_node(dir.path(), &p, " /:* "), Err(FmError::InvalidName { .. })));
        assert!(matches!(rename_node(dir.path(), &p, "x\u{1}"), Err(FmError::InvalidName { .. })));
        let missing = rename_node(dir.path(), &rel(&["100.ACADEMIC", "07.Nope"]), "X");
        assert!(matches!(missing, Err(FmError::NotFound { .. })));
        assert_eq!(names(&dir.path().join("100.ACADEMIC")), ["01.Math", "02.Bio"]);
    }

    #[test]
    fn rename_cascade_skips_clashing_linked_folder_with_a_warning() {
        let dir = academic("rename-cascade");
        dir.mkdir("100.ACADEMIC/01.Math/98.Physics");
        let m = rename_node(dir.path(), &rel(&["100.ACADEMIC", "01.Math"]), "Physics").unwrap();
        assert_eq!(m.warnings.len(), 1, "{:?}", m.warnings);
        let node = dir.path().join("100.ACADEMIC/01.Physics");
        assert_eq!(names(&node), ["01.Algebra", "90.Physics", "98.Math", "98.Physics"]);
        let p = ["100.ACADEMIC", "01.Physics"];
        assert_eq!(yaml_type(dir.path(), &[p[0], p[1], "98.Math"]), "REV-L2");
        assert_eq!(yaml_type(dir.path(), &[p[0], p[1], "90.Physics"]), "RES");
    }

    #[cfg(windows)]
    #[test]
    fn rename_rolls_back_disk_and_cascade_when_yaml_save_fails() {
        let dir = academic("rename-rollback");
        let _held = break_tree_save(dir.path());
        let before = yaml(dir.path());
        let err = rename_node(dir.path(), &rel(&["100.ACADEMIC", "01.Math"]), "Physics").unwrap_err();
        assert!(matches!(err, FmError::RolledBack { .. }), "{err:?}");
        let node = dir.path().join("100.ACADEMIC/01.Math");
        assert_eq!(names(&node), ["01.Algebra", "90.Math", "98.Math"]);
        assert!(!dir.path().join("100.ACADEMIC/01.Physics").exists());
        assert_eq!(yaml(dir.path()), before);
    }

    #[test]
    fn noop_rename_reports_and_saves_the_sync() {
        let dir = academic("rename-noop");
        synced_yaml(dir.path());
        dir.mkdir("100.ACADEMIC/05.Fresh");
        let m = rename_node(dir.path(), &rel(&["100.ACADEMIC", "02.Bio"]), "bio").unwrap();
        assert!(m.tree.is_none() && !m.levels.is_empty());
        assert_eq!(yaml_type(dir.path(), &["100.ACADEMIC", "05.Fresh"]), "NODE-L2");
    }

    #[test]
    fn worknode_rename_edits_only_the_name_after_the_tracker() {
        let dir = storage("wkb-rename", &["100.A/PJ.001"], "100.A:
  type: NODE-L1
  PJ.001:
    type: WKB-L2
");
        let rel_wkb = rel(&["100.A", "PJ.001"]);
        let renamed = rename_node(dir.path(), &rel_wkb, "Fabi-web").unwrap();
        assert_eq!(renamed.select, Some(rel(&["100.A", "PJ.001_Fabi-web"])));
        assert_eq!(names(&dir.path().join("100.A")), ["PJ.001_Fabi-web"]);
        let cleared = rename_node(dir.path(), &rel(&["100.A", "PJ.001_Fabi-web"]), "").unwrap();
        assert_eq!(cleared.select, Some(rel_wkb));
        assert_eq!(names(&dir.path().join("100.A")), ["PJ.001"]);
    }

    #[test]
    fn rename_keeps_node_id_and_workboard_tracker_prefix() {
        let dir = storage("shape-rename", &["100.A/07.Old", "100.A/PJ.12_Site"], "100.A:
  type: NODE-L1
  07.Old: {type: NODE-L2}
  PJ.12_Site: {type: WKB-L2}
");
        let n = rename_node(dir.path(), &rel(&["100.A", "07.Old"]), "New").unwrap();
        assert_eq!(n.select, Some(rel(&["100.A", "07.New"])));
        let w = rename_node(dir.path(), &rel(&["100.A", "PJ.12_Site"]), "Shop").unwrap();
        assert_eq!(w.select, Some(rel(&["100.A", "PJ.12_Shop"])));
        assert_eq!(names(&dir.path().join("100.A")), ["07.New", "PJ.12_Shop"]);
    }

    #[test]
    fn rename_refuses_a_reserved_device_editable() {
        let dir = academic("shape-reserved");
        let err = rename_node(dir.path(), &rel(&["100.ACADEMIC", "02.Bio"]), "con");
        assert!(matches!(err, Err(FmError::InvalidName { .. })), "{err:?}");
        assert!(dir.path().join("100.ACADEMIC/02.Bio").is_dir());
    }

    #[test]
    fn legacy_workboard_rename_keeps_the_old_behaviour() {
        let old = "PJ.3_(25-01-02) Plans [Holder]_DOC_Old";
        let dir = storage("legacy-rename", &[&format!("100.A/{old}")], &format!("100.A:\n  type: NODE-L1\n  \"{old}\": {{type: WKB-L2}}\n"));
        let (fixed, _) = name_parts(old, true);
        let expected = compose_name(&fixed, "New", true);
        let m = rename_node(dir.path(), &rel(&["100.A", old]), "New").unwrap();
        assert_eq!(m.select, Some(rel(&["100.A", &expected])));
    }
}
