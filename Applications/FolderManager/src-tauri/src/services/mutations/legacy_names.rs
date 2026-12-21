// Runs the legacy workboard name migration planned by migrate_names, one journaled rename per folder, and can put the last run back.
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::rename::cascade_linked;
use super::{child_rel, ensure_free, load_synced_at, persist, scope, split};
use crate::domain::config::DATA_DIR;
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{io_err, join_rel, pin_into, resolve, validate_component, write_atomic, Journal, StorageLock};
use crate::infra::storage::db::{folder_key, Store};
use crate::services::migrate_names::{plan_legacy_names, ItemStatus, PlanItem};
use crate::services::tree::tree_store::{get_node, rename_key};

const OP: &str = "migrate names";
const UNDO_FILENAME: &str = "last-name-migration.yaml";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "reason")]
pub enum ApplyStatus {
    Renamed,
    Skipped(String),
    Failed(String),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyItem {
    pub path: Vec<String>,
    pub new_name: String,
    pub status: ApplyStatus,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    pub renamed: usize,
    pub skipped: usize,
    pub stopped: bool,
    pub items: Vec<ApplyItem>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Done {
    parent: Vec<String>,
    old: String,
    new: String,
}

fn undo_file(root: &Path) -> PathBuf {
    root.join(DATA_DIR).join(UNDO_FILENAME)
}

// Only the given old paths run when some are named; a fresh plan each time keeps a repeat run a no-op.
pub fn apply_legacy_names(root: &Path, only: Option<&[Vec<String>]>) -> R<ApplyReport> {
    let _lock = StorageLock::acquire(root)?;
    let mut items: Vec<PlanItem> = plan_legacy_names(root)?.items.into_iter().filter(|i| only.is_none_or(|o| o.contains(&i.path))).collect();
    // Deepest first, so a parent's rename never moves a path still waiting.
    items.sort_by(|a, b| b.path.len().cmp(&a.path.len()));
    let mut store = Store::open_or_create(root)?;
    let mut report = ApplyReport::default();
    let mut done = Vec::new();
    for item in items {
        let mut out = ApplyItem { path: item.path.clone(), new_name: item.new_name.clone(), status: ApplyStatus::Renamed, warnings: Vec::new() };
        match &item.status {
            ItemStatus::Ready => {}
            ItemStatus::Conflict(r) | ItemStatus::Invalid(r) => {
                out.status = ApplyStatus::Skipped(r.clone());
                report.skipped += 1;
                report.items.push(out);
                continue;
            }
        }
        let (old, parent) = split(&item.path)?;
        let new_key = folder_key(&child_rel(parent, &item.new_name));
        // Meta goes in first so a renamed folder never lacks it; a failed rename takes it back out.
        let renamed = store.set_node_meta(&new_key, &item.meta.changes()).and_then(|()| rename_one(root, parent, old, &item.new_name));
        match renamed {
            Ok(warnings) => {
                out.warnings = warnings;
                report.renamed += 1;
                done.push(Done { parent: parent.to_vec(), old: old.clone(), new: item.new_name.clone() });
                report.items.push(out);
            }
            Err(e) => {
                let cleared: Vec<(&str, Option<&str>)> = item.meta.changes().into_iter().map(|(k, _)| (k, None)).collect();
                if let Err(m) = store.set_node_meta(&new_key, &cleared) {
                    report.warnings.push(format!("Leftover metadata for {}: {m}", item.new_name));
                }
                out.status = ApplyStatus::Failed(e.to_string());
                report.stopped = true;
                report.items.push(out);
                break;
            }
        }
    }
    if !done.is_empty() {
        let saved = serde_yaml::to_string(&done).map_err(|e| e.to_string()).and_then(|t| write_atomic(&undo_file(root), t.as_bytes()).map_err(|e| e.to_string()));
        if let Err(e) = saved {
            report.warnings.push(format!("The migration cannot be undone: {e}"));
        }
    }
    Ok(report)
}

pub fn can_undo_legacy_names(root: &Path) -> bool {
    undo_file(root).is_file()
}

// Reversed order puts the shallowest folders back first, so each recorded parent path exists again.
pub fn undo_legacy_names(root: &Path) -> R<Vec<String>> {
    let _lock = StorageLock::acquire(root)?;
    let path = undo_file(root);
    let text = fs::read_to_string(&path).map_err(|e| io_err("read the last name migration", &path, &e))?;
    let done: Vec<Done> = serde_yaml::from_str(&text).map_err(|e| FmError::Internal { message: format!("{UNDO_FILENAME}: {e}") })?;
    // The undo file sits in the storage and can be edited, so its names pass the checks a request's would.
    for d in &done {
        resolve(root, &d.parent)?;
        validate_component(&d.old)?;
        validate_component(&d.new)?;
    }
    let mut store = Store::open_or_create(root)?;
    let mut warnings = Vec::new();
    for d in done.iter().rev() {
        if !join_rel(root, &d.parent).join(&d.new).is_dir() {
            warnings.push(format!("{} is no longer there", d.new));
            continue;
        }
        warnings.extend(rename_one(root, &d.parent, &d.new, &d.old)?);
        let keys = ["created", "breadcrumb", "owner", "kind"].map(|k| (k, None));
        store.set_node_meta(&folder_key(&child_rel(&d.parent, &d.new)), &keys)?;
    }
    fs::remove_file(&path).map_err(|e| io_err("remove the last name migration", &path, &e))?;
    Ok(warnings)
}

fn rename_one(root: &Path, parent: &[String], old: &str, new: &str) -> R<Vec<String>> {
    validate_component(new)?;
    let (mut data, synced) = load_synced_at(root, parent)?;
    let parent_abs = join_rel(root, parent);
    ensure_free(&parent_abs, get_node(&data, parent), new, &[old])?;
    let new_abs = parent_abs.join(new);
    let new_rel = child_rel(parent, new);
    let mut journal = Journal::new();
    journal.rename_in(root, &parent_abs.join(old), &new_abs)?;
    rename_key(&mut data, parent, old, new);
    let held = match pin_into(root, &new_abs) {
        Ok(pin) => pin,
        Err(e) => return Err(journal.abort(OP, e)),
    };
    let warnings = cascade_linked(&mut journal, &mut data, &new_abs, &new_rel, old, new);
    drop(held);
    persist(root, &data, journal, OP, &scope(&synced, vec![child_rel(parent, old), new_rel]))?;
    Ok(warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{legacy_workboard_storage, TempDir};

    #[test]
    fn applies_ready_items_deepest_first_and_stores_meta() {
        let (dir, rels) = legacy_workboard_storage("migrate-names-apply");
        let plan = plan_legacy_names(dir.path()).unwrap();
        let report = apply_legacy_names(dir.path(), None).unwrap();
        assert!(!report.stopped, "{:?}", report.items);
        assert_eq!((report.renamed, report.skipped), (plan.ready, plan.conflicts + plan.invalid));
        assert!(dir.path().join("100.WORK/PJ.145_Some-Project-Name/notes.txt").is_file());
        assert!(dir.path().join("100.WORK/01.Foo/PJ.147_Nested-Project").is_dir());
        let key = folder_key(&["100.WORK".to_string(), "PJ.145_Some-Project-Name".to_string()]);
        let meta = Store::open_existing(dir.path()).unwrap().unwrap().node_meta(&key).unwrap();
        assert_eq!(meta.get("owner").map(String::as_str), Some("Holder-A"));
        assert!(!meta.contains_key("date") && !meta.contains_key("holder"));
        for r in &rels {
            let skipped = report.items.iter().any(|i| &i.path == r && matches!(i.status, ApplyStatus::Skipped(_)));
            assert_eq!(dir.path().join(r.join("/")).is_dir(), skipped);
        }
    }

    #[test]
    fn a_second_run_renames_nothing() {
        let (dir, _) = legacy_workboard_storage("migrate-names-twice");
        apply_legacy_names(dir.path(), None).unwrap();
        let again = apply_legacy_names(dir.path(), None).unwrap();
        assert_eq!(again.renamed, 0);
        assert!(!again.stopped);
    }

    #[test]
    fn only_named_paths_run_and_conflicts_are_skipped() {
        let dir = TempDir::new("migrate-names-only");
        dir.mkdir("100.WORK/PJ.1_(25-01-01) A [H]_DOC_One");
        dir.mkdir("100.WORK/PJ.2_(25-01-02) B_DOC_Two");
        dir.mkdir("100.WORK/PJ.3_(25-01-03) C_DOC_Taken");
        dir.mkdir("100.WORK/PJ.3_Taken");
        let one = vec!["100.WORK".to_string(), "PJ.1_(25-01-01) A [H]_DOC_One".to_string()];
        let taken = vec!["100.WORK".to_string(), "PJ.3_(25-01-03) C_DOC_Taken".to_string()];
        let report = apply_legacy_names(dir.path(), Some(&[one, taken.clone()])).unwrap();
        assert_eq!((report.renamed, report.skipped), (1, 1));
        assert!(dir.path().join("100.WORK/PJ.1_One").is_dir());
        assert!(dir.path().join("100.WORK/PJ.2_(25-01-02) B_DOC_Two").is_dir());
        assert!(dir.path().join(taken.join("/")).is_dir());
    }

    #[test]
    fn undo_puts_the_whole_run_back() {
        let (dir, rels) = legacy_workboard_storage("migrate-names-undo");
        apply_legacy_names(dir.path(), None).unwrap();
        assert!(can_undo_legacy_names(dir.path()));
        let warnings = undo_legacy_names(dir.path()).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        for r in &rels { assert!(dir.path().join(r.join("/")).is_dir()); }
        assert!(!can_undo_legacy_names(dir.path()));
        let key = folder_key(&["100.WORK".to_string(), "PJ.145_Some-Project-Name".to_string()]);
        assert!(Store::open_existing(dir.path()).unwrap().unwrap().node_meta(&key).unwrap().is_empty());
    }
}
