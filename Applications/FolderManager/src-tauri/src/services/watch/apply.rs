// Applies one batch of changed paths to ant.db, syncing only the subtrees the paths fall in.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_yaml::Mapping;

use super::filter::{is_own_write, needs_full, relative};
use super::targets::targets;
use super::{log, ApplyReport};
use crate::domain::error::R;
use crate::infra::fs_safe::StorageLock;
use crate::infra::storage::db::db_path;
use crate::services::tree::tree_store;

pub(super) fn apply(root: &Path, changed: &[PathBuf], rescan: Option<&str>) -> R<ApplyReport> {
    if let Some(report) = skip_without_db(root, changed.len()) {
        return Ok(report);
    }
    let mut rels = BTreeSet::new();
    let mut skipped = 0;
    for path in changed {
        match relative(root, path).filter(|rel| !is_own_write(rel)) {
            Some(rel) => {
                rels.insert(rel);
            }
            None => skipped += 1,
        }
    }
    let rels: Vec<Vec<String>> = rels.into_iter().collect();
    let reason = rescan.map(str::to_string).or_else(|| needs_full(rels.len()).then(|| format!("{} changed paths", rels.len())));
    // A full sync tells the window to rescan, so listing every parent would only be noise.
    let folders = if reason.is_some() { Vec::new() } else { parents(&rels) };
    let mut report = ApplyReport { paths: rels.len(), full: reason.is_some(), skipped, saved: false, folders, dictionary: false };
    if let Some(reason) = &reason {
        log("info", &format!("Watch: full sync ({reason})"));
    }
    if rels.is_empty() && !report.full {
        return Ok(report);
    }
    // The unlocked pass keeps a batch that changes nothing from taking the lock or writing ant.db.
    let base = tree_store::load(root)?;
    let mut data = base.clone();
    let (dirty, mut touched) = sync(root, &mut data, &rels, report.full)?;
    report.full = touched.is_none();
    if !dirty {
        return Ok(report);
    }
    // Reloading under the file lock keeps this save from overwriting another process's edit.
    let _lock = StorageLock::acquire(root)?;
    if let Some(report) = skip_without_db(root, changed.len()) {
        return Ok(report);
    }
    let fresh = tree_store::load(root)?;
    // An untouched db means the unlocked pass already holds the synced tree, so the disk walk is not repeated.
    if fresh != base {
        data = fresh;
        touched = sync(root, &mut data, &rels, report.full)?.1;
    }
    match touched {
        Some(paths) if !paths.is_empty() => tree_store::save_paths(root, &data, &paths)?,
        _ => tree_store::save(root, &data)?,
    }
    report.saved = true;
    Ok(report)
}

// A rebuilt db would look healthy and hide the recovery prompt, so only the window's load after the health check creates one.
fn skip_without_db(root: &Path, changed: usize) -> Option<ApplyReport> {
    if db_path(root).is_file() {
        return None;
    }
    log("warning", &format!("Watch: {changed} changed paths skipped, {} has no ant.db", root.display()));
    Some(ApplyReport { paths: 0, full: false, skipped: changed, saved: false, folders: Vec::new(), dictionary: false })
}

// The window re-lists these levels: a path appearing, vanishing or renaming changes its parent's listing.
fn parents(rels: &[Vec<String>]) -> Vec<Vec<String>> {
    let set: BTreeSet<Vec<String>> = rels.iter().map(|rel| rel[..rel.len().saturating_sub(1)].to_vec()).collect();
    set.into_iter().collect()
}

// A change at the storage root makes its target the root itself, which is a full sync; `None` marks the whole tree as touched.
fn sync(root: &Path, data: &mut Mapping, rels: &[Vec<String>], full: bool) -> R<(bool, Option<Vec<Vec<String>>>)> {
    let nodes = targets(data, rels);
    if full || nodes.iter().any(Vec::is_empty) {
        return Ok((tree_store::sync(root, data)?, None));
    }
    let mut touched = Vec::new();
    for rel in nodes {
        if let Some(node) = tree_store::get_node_mut(data, &rel) {
            if tree_store::sync_subtree(root, &rel, node)? {
                touched.push(rel);
            }
        }
    }
    Ok((!touched.is_empty(), Some(touched)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{rel, remove_db, work, yaml};
    use crate::services::watch::apply_batch;

    #[test]
    fn a_new_folder_under_a_node_reaches_the_tree_and_ant_db() {
        let dir = work("watch-new");
        dir.mkdir("100.WORK/06.New/01.Deep");
        dir.mkdir("200.Other");
        let report = apply_batch(dir.path(), &[dir.path().join("100.WORK/06.New")]).unwrap();
        assert_eq!(report, ApplyReport { paths: 1, full: false, skipped: 0, saved: true, folders: vec![rel(&["100.WORK"])], dictionary: false });
        let data = yaml(dir.path());
        assert_eq!(tree_store::get_type(&data, &rel(&["100.WORK", "06.New"])), "NODE-L2");
        assert_eq!(tree_store::get_type(&data, &rel(&["100.WORK", "06.New", "01.Deep"])), "NODE-L3");
        assert!(tree_store::get_node(&data, &rel(&["200.Other"])).is_none());
    }

    #[test]
    fn a_missing_db_is_not_recreated_and_the_window_hears_nothing() {
        let dir = work("watch-no-db");
        remove_db(dir.path());
        dir.mkdir("100.WORK/06.New");
        let quiet = ApplyReport { paths: 0, full: false, skipped: 1, saved: false, folders: vec![], dictionary: false };
        assert_eq!(apply_batch(dir.path(), &[dir.path().join("100.WORK/06.New")]).unwrap(), quiet);
        assert!(!db_path(dir.path()).exists());
        let report = apply(dir.path(), &[], Some("overflow")).unwrap();
        assert!(!report.saved && !report.full, "{report:?}");
        assert!(!db_path(dir.path()).exists());
    }

    #[test]
    fn the_sync_writes_do_not_trigger_another_sync() {
        let dir = work("watch-loop");
        dir.mkdir("100.WORK/06.New");
        apply_batch(dir.path(), &[dir.path().join("100.WORK/06.New")]).unwrap();
        assert!(!apply_batch(dir.path(), &[dir.path().join("100.WORK/06.New")]).unwrap().saved);
        let before = std::fs::metadata(db_path(dir.path())).unwrap().modified().unwrap();
        let own = [".ant/ant.db", ".ant/ant.db-journal", "999.Settings/00.Core/.FolderManager.lock"].map(|p| dir.path().join(p));
        let report = apply_batch(dir.path(), &own).unwrap();
        assert_eq!(report, ApplyReport { paths: 0, full: false, skipped: 3, saved: false, folders: vec![], dictionary: false });
        assert_eq!(std::fs::metadata(db_path(dir.path())).unwrap().modified().unwrap(), before);
    }

    #[test]
    fn a_root_level_folder_or_a_rescan_syncs_the_whole_tree() {
        let dir = work("watch-full");
        dir.mkdir("200.Other/01.X");
        let report = apply_batch(dir.path(), &[dir.path().join("200.Other")]).unwrap();
        assert!(report.full && report.saved);
        assert_eq!(tree_store::get_type(&yaml(dir.path()), &rel(&["200.Other", "01.X"])), "NODE-L2");
        dir.mkdir("100.WORK/02.B/01.Y");
        assert!(apply(dir.path(), &[], Some("overflow")).unwrap().full);
        assert_eq!(tree_store::get_type(&yaml(dir.path()), &rel(&["100.WORK", "02.B", "01.Y"])), "NODE-L3");
    }
}
