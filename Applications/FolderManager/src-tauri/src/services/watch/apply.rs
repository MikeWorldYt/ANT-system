// Applies one batch of changed paths to ant.db, reading, syncing and writing only the subtrees the paths fall in.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_yaml::{Mapping, Value};

use super::filter::{is_own_write, needs_full, relative};
use super::targets::targets;
use super::{log, ApplyReport};
use crate::domain::error::R;
use crate::domain::tree_types::META_KEYS;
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
    if report.full {
        return apply_full(root, changed.len(), report);
    }
    // The unlocked pass keeps a batch that changes nothing from taking the lock or writing ant.db.
    let Some((_, touched)) = scoped(root, &rels)? else { return apply_full(root, changed.len(), ApplyReport { full: true, ..report }) };
    if touched.is_empty() {
        return Ok(report);
    }
    // Reloading under the file lock keeps this save from overwriting another process's edit; the scoped walk is cheap to repeat.
    let lock = StorageLock::acquire(root)?;
    if let Some(report) = skip_without_db(root, changed.len()) {
        return Ok(report);
    }
    let Some((data, touched)) = scoped(root, &rels)? else {
        drop(lock);
        return apply_full(root, changed.len(), ApplyReport { full: true, ..report });
    };
    if !touched.is_empty() {
        tree_store::save_paths(root, &data, &touched)?;
        report.saved = true;
    }
    Ok(report)
}

// Overflow, a rescan or a change at the storage root: the whole tree is synced, but saved subtree by subtree like any batch.
fn apply_full(root: &Path, changed: usize, mut report: ApplyReport) -> R<ApplyReport> {
    let (mut data, mark) = tree_store::load_marked(root)?;
    let mut touched = sync_full(root, &mut data)?;
    if touched.is_empty() {
        return Ok(report);
    }
    let _lock = StorageLock::acquire(root)?;
    if let Some(report) = skip_without_db(root, changed) {
        return Ok(report);
    }
    // An untouched db means the unlocked pass already holds the synced tree, so the disk walk is not repeated.
    if let Some(fresh) = tree_store::reload_changed(root, &mark)? {
        data = fresh;
        touched = sync_full(root, &mut data)?;
    }
    if !touched.is_empty() {
        tree_store::save_paths(root, &data, &touched)?;
        report.saved = true;
    }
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

// Reads only the target subtrees and their ancestors; `None` when a target is the storage root itself, which needs a full sync.
fn scoped(root: &Path, rels: &[Vec<String>]) -> R<Option<(Mapping, Vec<Vec<String>>)>> {
    let nodes = targets(&tree_store::load_paths(root, rels)?, rels);
    if nodes.iter().any(Vec::is_empty) {
        return Ok(None);
    }
    let mut data = Mapping::new();
    for rel in &nodes {
        merge(&mut data, tree_store::load_level(root, rel)?);
    }
    let mut touched = Vec::new();
    for rel in nodes {
        if let Some(node) = tree_store::get_node_mut(&mut data, &rel) {
            if tree_store::sync_subtree(root, &rel, node)? {
                touched.push(rel);
            }
        }
    }
    Ok(Some((data, touched)))
}

// Targets never nest, so the loaded levels only overlap on their shared ancestors' own entries.
fn merge(into: &mut Mapping, from: Mapping) {
    for (key, value) in from {
        match value {
            Value::Mapping(more) if matches!(into.get(&key), Some(Value::Mapping(_))) => {
                if let Some(Value::Mapping(held)) = into.get_mut(&key) {
                    merge(held, more);
                }
            }
            value => {
                if !into.contains_key(&key) {
                    into.insert(key, value);
                }
            }
        }
    }
}

// Every top-level folder before and after the sync, so one the sync dropped is written as gone too.
fn sync_full(root: &Path, data: &mut Mapping) -> R<Vec<Vec<String>>> {
    let mut tops = top_level(data);
    if !tree_store::sync(root, data)? {
        return Ok(Vec::new());
    }
    tops.extend(top_level(data));
    tops.sort();
    tops.dedup();
    Ok(tops)
}

fn top_level(data: &Mapping) -> Vec<Vec<String>> {
    data.iter()
        .filter(|(_, value)| value.is_mapping())
        .filter_map(|(key, _)| key.as_str())
        .filter(|name| !META_KEYS.contains(name))
        .map(|name| vec![name.to_string()])
        .collect()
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
    fn a_batch_in_two_branches_keeps_their_ghosts_and_leaves_the_rest_unsynced() {
        let dir = work("watch-scoped");
        dir.mkdir("100.WORK/01.A/02.New");
        dir.mkdir("100.WORK/02.B/01.Deep");
        dir.mkdir("100.WORK/03.C/01.Unwatched");
        let batch = ["100.WORK/01.A/02.New", "100.WORK/02.B/01.Deep", "100.WORK/05.Ghost"].map(|p| dir.path().join(p));
        let report = apply_batch(dir.path(), &batch).unwrap();
        assert!(report.saved && !report.full, "{report:?}");
        let data = yaml(dir.path());
        assert_eq!(tree_store::get_type(&data, &rel(&["100.WORK", "01.A", "02.New"])), "NODE-L3");
        assert_eq!(tree_store::get_type(&data, &rel(&["100.WORK", "02.B", "01.Deep"])), "NODE-L3");
        assert!(tree_store::get_node(&data, &rel(&["100.WORK", "01.A", "01.Keep"])).is_some());
        assert!(tree_store::get_node(&data, &rel(&["100.WORK", "05.Ghost"])).is_some());
        assert!(tree_store::get_node(&data, &rel(&["100.WORK", "03.C", "01.Unwatched"])).is_none());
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
