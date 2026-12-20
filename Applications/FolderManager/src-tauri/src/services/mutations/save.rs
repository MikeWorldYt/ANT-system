// Loading and saving the tree around a mutation, with new folder ids registered on the way.
use std::collections::BTreeSet;
use std::path::Path;

use serde_yaml::{Mapping, Value};

use super::result::after_commit;
use super::{finish, Mutation};
use crate::domain::config::REVIEW_FOLDER;
use crate::domain::tree_types::child_entries;
use crate::domain::model::Copies;
use crate::domain::error::R;
use crate::infra::footprint_file::read_id;
use crate::infra::fs_safe::{join_rel, Journal};
use crate::services::index::footprint;
use crate::services::tree::tree_store;

// New .ant folders get their id now; true means a folder moved outside the app was re-keyed, which is not a local change.
pub(crate) fn register_ids(root: &Path, data: &mut Mapping, warnings: &mut Vec<String>) -> bool {
    register(root, data, None, warnings)
}

// One edit checks only its own folders and their parent chain; a folder whose id the tree already holds needs nothing.
pub(crate) fn register_ids_at(root: &Path, data: &mut Mapping, touched: &[Vec<String>], warnings: &mut Vec<String>) -> bool {
    if touched.iter().all(|rel| registered(root, data, rel)) {
        return false;
    }
    register(root, data, Some(touched), warnings)
}

fn registered(root: &Path, data: &Mapping, rel: &[String]) -> bool {
    let uid = tree_store::get_node(data, rel).and_then(|node| node.get("uid")).and_then(Value::as_str);
    uid.is_some() && read_id(&join_rel(root, rel)).as_deref() == uid
}

fn register(root: &Path, data: &mut Mapping, touched: Option<&[Vec<String>]>, warnings: &mut Vec<String>) -> bool {
    let shape = node_paths(data);
    let plan = match touched {
        Some(touched) => footprint::plan_at(root, data, Copies::Ignore, touched),
        None => footprint::plan(root, data, Copies::Ignore),
    };
    match plan.map(|plan| plan.changed) {
        Ok(true) => {
            if let Err(e) = tree_store::save(root, data) {
                warnings.push(format!("Could not save moved folders: {e}"));
            }
            node_paths(data) != shape
        }
        Ok(false) => false,
        Err(e) => {
            warnings.push(format!("Could not assign folder ids: {e}"));
            false
        }
    }
}

fn node_paths(data: &Mapping) -> BTreeSet<Vec<String>> {
    fn walk(node: &Mapping, rel: &mut Vec<String>, out: &mut BTreeSet<Vec<String>>) {
        for (name, child) in child_entries(node) {
            rel.push(name.to_string());
            out.insert(rel.clone());
            walk(child, rel, out);
            rel.pop();
        }
    }
    let mut out = BTreeSet::new();
    walk(data, &mut Vec::new(), &mut out);
    out
}

// What a sync found out of date on disk; a folder list is a known scope, `unscoped` means rows may differ anywhere.
#[derive(Debug, Default)]
pub(crate) struct Drift {
    paths: Vec<Vec<String>>,
    unscoped: bool,
}

impl Drift {
    pub(crate) fn unscoped(on: bool) -> Self {
        Self { paths: Vec::new(), unscoped: on }
    }

    pub(crate) fn any(&self) -> bool {
        self.unscoped || !self.paths.is_empty()
    }

    pub(crate) fn absorb(&mut self, other: Drift) {
        self.unscoped |= other.unscoped;
        self.paths.extend(other.paths);
    }

    pub(crate) fn or_unscoped(mut self, on: bool) -> Self {
        self.unscoped |= on;
        self
    }
}

// Ordinary mutations list only the levels down to `dir`; the folders that sync changed are saved with the mutation, and drift elsewhere is left to the watcher.
pub(crate) fn load_synced_at(root: &Path, dir: &[String]) -> R<(Mapping, Drift)> {
    sync_loaded_at(root, dir, tree_store::load(root)?)
}

// For a caller that already holds the tree, so it is not read twice.
pub(crate) fn sync_loaded_at(root: &Path, dir: &[String], mut data: Mapping) -> R<(Mapping, Drift)> {
    let drift = sync_branch_drift(root, &mut data, dir)?;
    Ok((data, drift))
}

// Reads only the branches of `dirs`; true marks that partial tree. Drift beyond the subtrees read, a legacy rename, the root or the review root (whose links come from every branch) read the whole tree, as a save or a level built from a partial one would lose rows.
pub(crate) fn load_scoped(root: &Path, dirs: &[&[String]]) -> R<(Mapping, Drift, bool)> {
    let review = |dir: &[String]| matches!(dir, [top] if top.eq_ignore_ascii_case(REVIEW_FOLDER));
    if !dirs.iter().any(|dir| dir.is_empty() || review(*dir)) {
        let mut data = tree_store::load_branches(root, dirs)?;
        let drift = sync_dirs(root, &mut data, dirs)?;
        let inside = drift.paths.iter().all(|p| dirs.iter().any(|dir| p.len() > dir.len() && p.starts_with(dir)));
        if !drift.unscoped && inside {
            return Ok((data, drift, true));
        }
    }
    let mut data = tree_store::load(root)?;
    let drift = sync_dirs(root, &mut data, dirs)?;
    Ok((data, drift, false))
}

fn sync_dirs(root: &Path, data: &mut Mapping, dirs: &[&[String]]) -> R<Drift> {
    let mut drift = Drift::default();
    for dir in dirs {
        drift.absorb(sync_branch_drift(root, data, dir)?);
    }
    Ok(drift)
}

// Drift inside a touched subtree makes finish return the whole tree, which a partial tree cannot build, so that case reads the full tree just saved.
pub(crate) fn finish_loaded(root: &Path, data: &Mapping, partial: bool, select: Option<Vec<String>>, warnings: Vec<String>, touched: Vec<Vec<String>>) -> Mutation {
    if !partial || !subtree_drifts(root, data, &touched) {
        return finish(root, data, false, select, warnings, touched);
    }
    match tree_store::load(root) {
        Ok(full) => finish(root, &full, false, select, warnings, touched),
        Err(e) => after_commit(root, Err(e), select, warnings, touched),
    }
}

// A failed sync counts as no drift here, so finish meets it again and reports it.
fn subtree_drifts(root: &Path, data: &Mapping, touched: &[Vec<String>]) -> bool {
    touched.iter().any(|rel| tree_store::get_node(data, rel).is_some_and(|node| matches!(tree_store::sync_subtree(root, rel, &mut node.clone()), Ok(true))))
}

pub(crate) fn sync_branch_drift(root: &Path, data: &mut Mapping, dir: &[String]) -> R<Drift> {
    let (renamed, paths) = tree_store::sync_branch_paths(root, data, dir)?;
    Ok(Drift { paths, unscoped: renamed })
}

// The touched paths plus the folders the sync changed, so they are saved and patched too; unscoped drift empties it (the whole tree).
pub(crate) fn scope(drift: &Drift, mut touched: Vec<Vec<String>>) -> Vec<Vec<String>> {
    if drift.unscoped {
        return Vec::new();
    }
    for path in &drift.paths {
        if !touched.contains(path) {
            touched.push(path.clone());
        }
    }
    touched
}

pub(crate) fn persist(root: &Path, data: &Mapping, journal: Journal, op: &str, touched: &[Vec<String>]) -> R<()> {
    let saved = if touched.is_empty() { tree_store::save(root, data) } else { tree_store::save_paths(root, data, touched) };
    match saved {
        Ok(()) => {
            journal.commit();
            Ok(())
        }
        Err(e) => Err(journal.abort(op, e)),
    }
}
