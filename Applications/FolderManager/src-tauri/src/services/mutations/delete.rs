// Reorder nodes by swapping their numeric ids, and delete folders (to the Recycle Bin) or ghost records.
use std::fs;
use std::path::Path;

use serde::Serialize;

use super::save::{finish_loaded, load_scoped};
use super::{locate, parent_of, persist, scope, split, subtrees, Mutation, Target};
use crate::domain::config::is_meta_dir;
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{dir_entries, io_err, pin_links, redirects, Journal, StorageLock};
use crate::services::tree::tree_node::is_reserved;
use crate::services::tree::tree_store::{self, delete_key, is_locked_type};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletePreview {
    pub ghost: bool,
    pub files: usize,
    pub dirs: usize,
}

pub fn inspect_delete(root: &Path, rel: &[String]) -> R<DeletePreview> {
    let (data, _, _) = load_scoped(root, &[parent_of(rel)])?;
    let target = locate(root, &data, rel)?;
    guard_delete(rel, &target)?;
    if target.ghost {
        return Ok(DeletePreview { ghost: true, files: 0, dirs: 0 });
    }
    let (files, dirs) = count_contents(&target.abs)?;
    Ok(DeletePreview { ghost: false, files, dirs })
}

// The Recycle Bin takes the folder from its own place under the lock, so the tree and the disk change together.
pub fn delete_node(
    root: &Path,
    rel: &[String],
    expect_ghost: bool,
    confirm_non_empty: bool,
    recycle: impl FnOnce(&Path) -> Result<(), String>,
) -> R<Mutation> {
    let _lock = StorageLock::acquire(root)?;
    let (mut data, synced, partial) = load_scoped(root, &[parent_of(rel)])?;
    let target = locate(root, &data, rel)?;
    if target.ghost != expect_ghost {
        return Err(FmError::Stale { rel_parts: rel.to_vec() });
    }
    guard_delete(rel, &target)?;
    let (name, parent) = split(rel)?;
    let before = subtrees(&data, &[rel.to_vec()]);
    if target.ghost {
        if !delete_key(&mut data, parent, name) {
            return Err(FmError::NotFound { rel_parts: rel.to_vec() });
        }
        tree_store::save_paths(root, &data, &scope(&synced, vec![rel.to_vec()]))?;
        return Ok(finish_loaded(root, &data, partial, None, Vec::new(), scope(&synced, vec![rel.to_vec()])).replacing(before));
    }
    let (files, dirs) = count_contents(&target.abs)?;
    if files + dirs > 0 && !confirm_non_empty {
        return Err(FmError::NeedsConfirmation { files, dirs });
    }
    // The shell's Recycle Bin takes a path, not a handle, so only the folders above the item stay held while it goes.
    pin_links(root, &target.abs).and_then(|_pin| move_to_bin(&target.abs, recycle))?;
    delete_key(&mut data, parent, name);
    persist(root, &data, Journal::new(), "delete", &scope(&synced, vec![rel.to_vec()]))?;
    Ok(finish_loaded(root, &data, partial, None, Vec::new(), scope(&synced, vec![rel.to_vec()])).replacing(before))
}

// A locked ghost is only a stale record, so it may go; a locked real folder may not.
// A failed recycle leaves the item where it is, so the caller changes nothing else.
pub(crate) fn move_to_bin(path: &Path, recycle: impl FnOnce(&Path) -> Result<(), String>) -> R<()> {
    recycle(path).map_err(|message| FmError::Io { op: "send to the Recycle Bin".to_string(), path: path.display().to_string(), message, os_code: None })
}

fn guard_delete(rel: &[String], target: &Target) -> R<()> {
    if is_reserved(rel) {
        return Err(FmError::Reserved { rel_parts: rel.to_vec() });
    }
    if !target.ghost && is_locked_type(&target.node_type) {
        return Err(FmError::Locked { rel_parts: rel.to_vec(), node_type: target.node_type.clone() });
    }
    Ok(())
}

// Links and junctions are counted but never followed; cloud placeholders are real folders and are entered.
// Only the app's own `.ant` folders are skipped; hidden user files still count, or a folder holding them would be deleted unasked.
fn count_contents(dir: &Path) -> R<(usize, usize)> {
    let (mut files, mut dirs) = (0, 0);
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        for entry in dir_entries(&current, "list folder")? {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let meta = fs::symlink_metadata(&path).map_err(|e| io_err("inspect path", &path, &e))?;
            if meta.is_dir() && is_meta_dir(&name) {
                continue;
            }
            if meta.is_dir() {
                dirs += 1;
                if !redirects(&path, &meta)? {
                    pending.push(path);
                }
            } else {
                files += 1;
            }
        }
    }
    Ok((files, dirs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::config::TRASH_DIR;
    use crate::test_support::*;
    use crate::services::tree::tree_store::get_node;

    #[test]
    fn delete_ghost_only_touches_yaml_and_checks_expectation() {
        let dir = work("delete-ghost");
        let ghost = rel(&["100.WORK", "05.Ghost"]);
        let stale = delete_with(dir.path(), &ghost, false, false, ok_recycle);
        assert!(matches!(stale, Err(FmError::Stale { .. })));
        let real = delete_with(dir.path(), &rel(&["100.WORK", "02.B"]), true, false, ok_recycle);
        assert!(matches!(real, Err(FmError::Stale { .. })));
        assert_eq!(inspect_delete(dir.path(), &ghost).unwrap(), DeletePreview { ghost: true, files: 0, dirs: 0 });
        let m = delete_with(dir.path(), &ghost, true, false, |_| panic!("no disk delete")).unwrap();
        assert!(m.select.is_none());
        assert!(get_node(&yaml(dir.path()), &ghost).is_none());
        assert!(dir.path().join("100.WORK/02.B").is_dir());
    }

    #[test]
    fn delete_empty_folder_goes_to_the_recycle_bin() {
        let dir = work("delete-empty");
        let p = rel(&["100.WORK", "02.B"]);
        assert_eq!(inspect_delete(dir.path(), &p).unwrap(), DeletePreview { ghost: false, files: 0, dirs: 0 });
        let m = delete_with(dir.path(), &p, false, false, ok_recycle).unwrap();
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);
        assert!(!dir.path().join("100.WORK/02.B").exists());
        assert!(get_node(&yaml(dir.path()), &p).is_none());
    }

    #[test]
    fn delete_non_empty_needs_confirmation_and_a_failed_recycle_changes_nothing() {
        let dir = work("delete-full");
        fs::write(dir.path().join("100.WORK/01.A/01.Keep/notes.txt"), "keep me").unwrap();
        let p = rel(&["100.WORK", "01.A"]);
        assert_eq!(inspect_delete(dir.path(), &p).unwrap(), DeletePreview { ghost: false, files: 1, dirs: 1 });
        let refused = delete_with(dir.path(), &p, false, false, ok_recycle);
        assert!(matches!(refused, Err(FmError::NeedsConfirmation { files: 1, dirs: 1 })));
        let failed = delete_with(dir.path(), &p, false, true, |_| Err("bin unavailable".to_string()));
        assert!(matches!(failed, Err(FmError::Io { .. })), "{failed:?}");
        assert_eq!(fs::read_to_string(dir.path().join("100.WORK/01.A/01.Keep/notes.txt")).unwrap(), "keep me");
        assert!(get_node(&yaml(dir.path()), &p).is_some());
    }

    #[test]
    fn delete_refuses_reserved_and_locked_folders_but_not_locked_ghosts() {
        let dir = storage("delete-refuse", &["100.WORK/98.Rev", "998.Review"], "100.WORK:\n  97.Gone: {type: TPL}\n");
        for reserved in ["999.Settings", "998.Review"] {
            let err = delete_with(dir.path(), &rel(&[reserved]), false, true, ok_recycle);
            assert!(matches!(err, Err(FmError::Reserved { .. })), "{reserved}");
        }
        let locked = delete_with(dir.path(), &rel(&["100.WORK", "98.Rev"]), false, true, ok_recycle);
        assert!(matches!(locked, Err(FmError::Locked { .. })));
        delete_with(dir.path(), &rel(&["100.WORK", "97.Gone"]), true, false, ok_recycle).unwrap();
        assert!(dir.path().join("100.WORK/98.Rev").is_dir() && dir.path().join("999.Settings").is_dir());
    }

    #[test]
    fn delete_refuses_reserved_names_in_any_case() {
        let dir = storage("delete-reserved-case", &["100.WORK"], "998.review: {type: REV}\n999.SETTINGS: {type: CFG}\n");
        for name in ["998.review", "999.SETTINGS"] {
            let err = delete_with(dir.path(), &rel(&[name]), true, false, ok_recycle);
            assert!(matches!(err, Err(FmError::Reserved { .. })), "{name}: {err:?}");
        }
        assert!(get_node(&yaml(dir.path()), &rel(&["998.review"])).is_some());
    }

    #[test]
    fn trash_records_cannot_be_deleted_as_ghosts_and_meta_folders_are_refused() {
        let dir = storage("delete-trash", &["100.WORK/type", ".ant-trash/old"], "100.WORK: {type: NODE-L1}\n.ant-trash: {type: NODE-L1}\n");
        let trash = delete_with(dir.path(), &rel(&[TRASH_DIR]), true, false, ok_recycle);
        assert!(matches!(trash, Err(FmError::InvalidPath { .. })), "{trash:?}");
        let meta = delete_with(dir.path(), &rel(&["100.WORK", "type"]), false, true, ok_recycle);
        assert!(matches!(meta, Err(FmError::InvalidName { .. })), "{meta:?}");
        assert!(dir.path().join("100.WORK/type").is_dir() && dir.path().join(".ant-trash/old").is_dir());
        assert_eq!(yaml_type(dir.path(), &["100.WORK"]), "NODE-L1");
    }

    #[test]
    fn delete_through_a_wrong_case_parent_only_drops_the_ghost_record() {
        let dir = work("delete-case");
        let mut data = yaml(dir.path());
        data.insert("100.work".into(), serde_yaml::from_str("02.B: {type: NODE-L2}").unwrap());
        crate::services::tree::tree_store::save(dir.path(), &data).unwrap();
        let p = rel(&["100.work", "02.B"]);
        assert!(matches!(delete_with(dir.path(), &p, false, true, ok_recycle), Err(FmError::Stale { .. })));
        delete_with(dir.path(), &p, true, false, |_| panic!("no disk delete")).unwrap();
        assert!(dir.path().join("100.WORK/02.B").is_dir());
        assert_eq!(yaml_type(dir.path(), &["100.WORK", "02.B"]), "NODE-L2");
    }

    #[test]
    fn a_synced_delete_reads_only_its_branch_and_drift_elsewhere_reads_the_whole_tree() {
        let dir = storage("delete-scoped", &["100.WORK/01.A/01.Keep", "100.WORK/02.B", "200.HOME/01.Deep/01.Leaf"], "{}");
        synced_yaml(dir.path());
        let work = rel(&["100.WORK"]);
        let (data, _, partial) = load_scoped(dir.path(), &[work.as_slice()]).unwrap();
        assert!(partial);
        assert!(get_node(&data, &rel(&["200.HOME"])).is_some() && get_node(&data, &rel(&["200.HOME", "01.Deep"])).is_none());
        assert!(get_node(&data, &rel(&["100.WORK", "01.A", "01.Keep"])).is_some());
        let m = delete_with(dir.path(), &rel(&["100.WORK", "02.B"]), false, false, ok_recycle).unwrap();
        assert!(m.tree.is_none() && m.levels.len() == 1);
        let stored = yaml(dir.path());
        assert!(get_node(&stored, &rel(&["100.WORK", "02.B"])).is_none());
        assert!(get_node(&stored, &rel(&["200.HOME", "01.Deep", "01.Leaf"])).is_some());
        dir.mkdir("300.NEW");
        let (data, drift, partial) = load_scoped(dir.path(), &[work.as_slice()]).unwrap();
        assert!(!partial && drift.any());
        assert!(get_node(&data, &rel(&["200.HOME", "01.Deep", "01.Leaf"])).is_some());
    }

    #[test]
    fn count_contents_ignores_ant_folders_but_counts_hidden_files() {
        let dir = work("count-meta");
        let folder = dir.path().join("100.WORK/02.B");
        fs::create_dir_all(folder.join(".ant")).unwrap();
        fs::write(folder.join(".ant/info.json"), "{}").unwrap();
        assert_eq!(count_contents(&folder).unwrap(), (0, 0));
        fs::write(folder.join(".hidden"), "x").unwrap();
        assert_eq!(count_contents(&folder).unwrap(), (1, 0));
        fs::remove_file(folder.join(".hidden")).unwrap();
        assert_eq!(count_contents(&folder).unwrap(), (0, 0));
        fs::create_dir_all(folder.join("sub/.ant")).unwrap();
        fs::write(folder.join("sub/.ant/info.json"), "{}").unwrap();
        fs::write(folder.join("sub/a.txt"), "x").unwrap();
        assert_eq!(count_contents(&folder).unwrap(), (1, 1));
    }

    #[cfg(windows)]
    #[test]
    fn count_contents_does_not_follow_junctions() {
        let dir = work("count-junction");
        let outside = crate::test_support::TempDir::new("count-outside");
        fs::write(outside.path().join("secret.txt"), "x").unwrap();
        let link = dir.path().join("100.WORK/02.B/j");
        if !crate::test_support::junction(&link, outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        assert_eq!(count_contents(&dir.path().join("100.WORK/02.B")).unwrap(), (0, 1));
        fs::remove_dir(&link).unwrap();
    }
}
