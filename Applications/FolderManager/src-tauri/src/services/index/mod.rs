// Data derived from the tree after each change: search fields, 998.Review shortcuts and folder ids.
pub mod after_mutation;
pub mod disk_search;
pub mod file_index;
pub mod file_search;
pub mod footprint;
pub mod node_names;
pub mod review_folders;
pub mod review_index;
mod review_symlinks;
pub mod review_update;
pub mod search_index;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_yaml::Mapping;

use crate::domain::error::R;
use crate::infra::fs_safe::io_err;
use crate::services::tree::tree_store;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewIndexEvent {
    pub(crate) phase: &'static str,
    pub(crate) failures: Vec<String>,
}

pub(crate) type Emit<'a> = &'a dyn Fn(&ReviewIndexEvent) -> Result<(), String>;

pub(crate) fn reindex(root: &Path, emit: Emit, rebuild: impl FnOnce(&Path, &Mapping) -> Vec<String>) -> Vec<String> {
    report(emit, || match tree_store::load(root) {
        Ok(data) => rebuild(root, &data),
        Err(e) => vec![e.to_string()],
    })
}

// Rebuilds from data the caller already loaded, so a snapshot's tree is not read twice.
pub(crate) fn reindex_data(root: &Path, emit: Emit, data: &Mapping, rebuild: impl FnOnce(&Path, &Mapping) -> Vec<String>) -> Vec<String> {
    report(emit, || rebuild(root, data))
}

// Updates only the touched branches and falls back to `rebuild` when that update cannot be trusted.
pub(crate) fn reindex_paths(
    root: &Path,
    emit: Emit,
    before: &[(Vec<String>, Mapping)],
    touched: &[Vec<String>],
    create: impl FnOnce(&[(PathBuf, PathBuf)]) -> Vec<String>,
    rebuild: impl FnOnce(&Path, &Mapping) -> Vec<String>,
) -> Vec<String> {
    report(emit, || {
        let quick = match crate::services::tree::review_links::review_dir(root) {
            Ok(Some(dir)) => scoped_tree(root, before, touched).map(|data| review_update::update_with(root, &dir, &data, before, touched, create)),
            // The full rebuild owns the report for a missing or linked 998.Review, and does no work then.
            _ => return full_rebuild(root, Vec::new(), rebuild),
        };
        match quick {
            Ok(Ok(failures)) => failures,
            Ok(Err(e)) => full_rebuild(root, vec![format!("the quick update failed, so it was rebuilt in full. {e}")], rebuild),
            Err(e) => vec![e.to_string()],
        }
    })
}

fn full_rebuild(root: &Path, mut failures: Vec<String>, rebuild: impl FnOnce(&Path, &Mapping) -> Vec<String>) -> Vec<String> {
    match tree_store::load(root) {
        Ok(data) => failures.extend(rebuild(root, &data)),
        Err(e) => failures.push(e.to_string()),
    }
    failures
}

// A shortcut name starts with its category's first character, so the touched categories and every one sharing an initial hold all the owners the quick update compares.
fn scoped_tree(root: &Path, before: &[(Vec<String>, Mapping)], touched: &[Vec<String>]) -> R<Mapping> {
    let mut tops = BTreeSet::new();
    for rel in touched.iter().chain(before.iter().map(|(rel, _)| rel)) {
        match rel.first() {
            Some(top) => tops.insert(top.clone()),
            None => return tree_store::load(root),
        };
    }
    let initials: BTreeSet<char> = tops.iter().filter_map(|top| top.to_lowercase().chars().next()).collect();
    // Listed raw, links included, as the full walk counts any category whose review folder resolves; a name the db lacks adds nothing.
    for entry in fs::read_dir(root).map_err(|e| io_err("list folder", root, &e))? {
        let name = entry.map_err(|e| io_err("list folder", root, &e))?.file_name().to_string_lossy().into_owned();
        if name.to_lowercase().chars().next().is_some_and(|c| initials.contains(&c)) {
            tops.insert(name);
        }
    }
    let mut data = Mapping::new();
    for top in &tops {
        data.extend(tree_store::load_level(root, std::slice::from_ref(top))?);
    }
    Ok(data)
}

// Failures are returned instead of raised: the mutation behind them is already committed.
fn report(emit: Emit, work: impl FnOnce() -> Vec<String>) -> Vec<String> {
    let mut notes = Vec::new();
    let mut send = |phase, failures: Vec<String>| {
        if let Err(why) = emit(&ReviewIndexEvent { phase, failures }) {
            notes.push(format!("Could not report the review index progress: {why}"));
        }
    };
    send("started", Vec::new());
    let failures = work();
    send("done", failures.clone());
    let mut all = failures;
    all.extend(notes);
    all
}
