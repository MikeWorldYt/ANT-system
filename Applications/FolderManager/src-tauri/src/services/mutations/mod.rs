// Rename, retype and add nodes, keeping disk folders, linked RES./REV. folders and the tree in step.
mod add;
mod automations;
mod board;
mod checks;
mod copy_answer;
mod delete;
mod favorite;
mod hidden;
mod important;
mod legacy_names;
mod file_drop;
mod file_ops;
mod shortcut_plan;
mod outputs;
mod folder_groups;
mod project_groups;
mod move_folder;
mod mutation;
mod user_flags;
mod rename;
mod reorder;
mod reorder_ids;
mod result;
mod resolve;
mod retype;
mod save;
mod sort_place;
mod support;
mod tags;
mod target;

pub use add::{add_next, add_node, add_node_named};
pub use board::{set_board, BoardCard};
pub use copy_answer::{answer_copy, CopyAnswer};
pub use delete::{delete_node, inspect_delete, DeletePreview};
pub use favorite::set_favorite;
pub use important::set_important;
pub use shortcut_plan::{link_in, shortcut_plan};
pub use file_ops::{add_folder, delete_file, file_path, rename_file, source_path};
pub use file_drop::{drop_files, move_in, DropOutcome};
pub(crate) use file_drop::{belongs_to_app, copy_whole, landing};
pub use move_folder::{move_folder, move_folder_as, move_to_review};
pub use user_flags::set_user_flag;
pub use rename::rename_node;
pub use legacy_names::{apply_legacy_names, can_undo_legacy_names, undo_legacy_names, ApplyReport};
pub use reorder::{move_node, MoveDirection};
pub use reorder_ids::{reorder_ids, reorder_plan, IdTarget, ReorderPlan};
pub use result::LevelPatch;
pub(crate) use result::finish;
pub use resolve::{preview_names, resolve_invalid, Pending, Resolution};
pub use hidden::{hidden_choices, set_hidden, set_link_hidden, HiddenChoice};
pub use outputs::{deliver, is_done, pending_output, restore, set_output};
pub use folder_groups::move_into_folders;
pub use sort_place::check_sort;
pub(crate) use sort_place::holds_untracked;
pub(crate) use project_groups::add_untracked;
pub use project_groups::{apply_project_groups, can_undo_project_sort, preview_project_groups, undo_project_sort, ProjectPlan};
pub use automations::{apply_template, check_template, create_template, make_template, outcome_defaults, set_default, set_review_automation, OutcomeDefaults, DEFAULT_OUTPUT, DEFAULT_OWNER, DEFAULT_STATUS, DEFAULT_TEMPLATE};
pub use retype::{set_details, set_node_type};
pub use tags::set_tags;
pub use support::{add_support, remove_support, support_rows, SupportRow};
pub use mutation::Mutation;
pub(crate) use mutation::subtrees;
pub(crate) use checks::{editable_target, ensure_free, guard_frozen};
pub(crate) use save::{load_synced_at, persist, register_ids, scope, sync_branch_drift, sync_loaded_at, Drift};
pub(crate) use target::{child_rel, locate, parent_of, split, Target};
use target::exactly_on_disk;

#[cfg(test)]
mod tests {
    use serde_yaml::{Mapping, Value};

    use super::*;
    use crate::domain::config::{EditableType, NewKind};
    use crate::domain::error::{FmError, R};
    use crate::infra::fs_safe::StorageLock;
    use crate::test_support::*;
    use crate::services::tree::tree_store::get_node;

    #[test]
    fn meta_key_folders_are_refused_and_the_parent_type_survives() {
        let dir = academic("meta-key");
        dir.mkdir("100.ACADEMIC/type");
        dir.mkdir("100.ACADEMIC/01.Math/status");
        let refused = |r: R<Mutation>| matches!(r, Err(FmError::InvalidName { .. }));
        assert!(refused(rename_node(dir.path(), &rel(&["100.ACADEMIC", "type"]), "X")));
        assert!(refused(set_node_type(dir.path(), &rel(&["100.ACADEMIC", "type"]), EditableType::Wkb, None)));
        assert!(refused(add_node(dir.path(), &rel(&["100.ACADEMIC", "01.Math", "status"]), NewKind::Node)));
        assert!(dir.path().join("100.ACADEMIC/type").is_dir());
        assert_eq!(yaml_type(dir.path(), &["100.ACADEMIC"]), "NODE-L1");
        let math = get_node(&yaml(dir.path()), &rel(&["100.ACADEMIC", "01.Math"])).unwrap().clone();
        assert_eq!(math.get("status").and_then(Value::as_str), Some("done"));
    }

    #[test]
    fn locate_needs_every_component_with_its_exact_case() {
        let dir = academic("locate-case");
        let data: Mapping = serde_yaml::from_str("100.academic:\n  02.Bio: {type: NODE-L2}\n").unwrap();
        let target = locate(dir.path(), &data, &rel(&["100.academic", "02.Bio"])).unwrap();
        assert!(target.ghost);
        assert!(!locate(dir.path(), &data, &rel(&["100.ACADEMIC", "02.Bio"])).unwrap().ghost);
    }

    #[test]
    fn mutations_refuse_while_another_process_holds_the_lock() {
        let dir = academic("locked-storage");
        let held = StorageLock::acquire(dir.path()).unwrap();
        let err = rename_node(dir.path(), &rel(&["100.ACADEMIC", "02.Bio"]), "Chem").unwrap_err();
        assert!(matches!(err, FmError::Io { ref op, .. } if op == "lock storage"), "{err:?}");
        assert!(dir.path().join("100.ACADEMIC/02.Bio").is_dir());
        drop(held);
        rename_node(dir.path(), &rel(&["100.ACADEMIC", "02.Bio"]), "Chem").unwrap();
    }
}
