// Brings the indexes up to date after a mutation, whoever ran it.
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_yaml::Mapping;

use super::{reindex, reindex_paths, search_index, Emit};
use crate::domain::error::R;
use crate::infra::fs_safe::io_err;
use crate::services::mutations::Mutation;
use crate::services::tree::tree_node::{build_children, fill_children, TreeNode};
use crate::services::tree::tree_store;

pub(crate) fn with_index(
    root: &Path,
    result: R<Mutation>,
    emit: Emit,
    create: impl FnOnce(&[(PathBuf, PathBuf)]) -> Vec<String>,
    rebuild: impl FnOnce(&Path, &Mapping) -> Vec<String>,
) -> R<Mutation> {
    let mut m = result?;
    // An unknown scope (no touched paths) or a failed reload leaves nothing to update in place, so it is rebuilt in full.
    let failures = if known_scope(&m) {
        reindex_paths(root, emit, &m.before, &m.touched, create, rebuild)
    } else {
        reindex(root, emit, rebuild)
    };
    m.warnings.extend(failures.into_iter().map(|f| format!("Review index: {f}")));
    with_search_index(root, Ok(m))
}

pub(crate) fn with_search_index(root: &Path, result: R<Mutation>) -> R<Mutation> {
    let mut m = result?;
    if known_scope(&m) {
        match search_index::update_paths(root, &m.touched_nodes(), &m.touched) {
            Ok(()) => return Ok(m),
            Err(e) => m.warnings.push(format!("Search index: the quick update failed, so it was rebuilt in full. {e}")),
        }
    } else if !m.touched.is_empty() && m.touched.iter().all(|rel| !rel.is_empty()) {
        // after_commit's empty fallback keeps the touched paths, so their subtrees are read again on their own before the whole tree is.
        match touched_subtrees(root, &m.touched).and_then(|nodes| search_index::update_paths(root, &nodes.iter().collect::<Vec<_>>(), &m.touched)) {
            Ok(()) => return Ok(m),
            Err(e) => m.warnings.push(format!("Search index: the update of the touched paths failed, so it was rebuilt in full. {e}")),
        }
    }
    // after_commit's empty fallback has no tree, so the tree is indexed instead of wiping the index.
    let indexed = match m.tree.as_ref().filter(|t| !t.nodes.is_empty()) {
        Some(tree) => search_index::rebuild_from_nodes(root, &tree.nodes),
        None => tree_store::load(root).and_then(|data| search_index::rebuild(root, &data)),
    };
    if let Err(e) = indexed {
        m.warnings.push(format!("Search index: {e}"));
    }
    Ok(m)
}

// Mirrors the parent-level patch a local mutation returns: each touched node filled from its parent's level, none under a ghost parent.
fn touched_subtrees(root: &Path, touched: &[Vec<String>]) -> R<Vec<TreeNode>> {
    let mut nodes = Vec::new();
    for rel in touched {
        let Some((_, parent)) = rel.split_last() else { continue };
        if !parent.is_empty() && !exactly_on_disk(root, parent)? {
            continue;
        }
        let data = tree_store::load_level(root, parent)?;
        let mut level = build_children(root, &data, parent)?;
        if let Some(at) = level.iter().position(|n| n.rel_parts == *rel) {
            let mut node = level.swap_remove(at);
            fill_children(root, &data, std::slice::from_mut(&mut node))?;
            nodes.push(node);
        }
    }
    Ok(nodes)
}

// Same test as the mutation's patch: exact names, because Windows would also open "01.math" for a tree key "01.Math".
fn exactly_on_disk(root: &Path, rel: &[String]) -> R<bool> {
    let mut dir = root.to_path_buf();
    for part in rel {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(io_err("list folder", &dir, &e)),
        };
        let mut is_dir = false;
        for entry in entries {
            let entry = entry.map_err(|e| io_err("list folder", &dir, &e))?;
            if entry.file_name() == part.as_str() {
                is_dir = entry.file_type().map_err(|e| io_err("inspect path", &entry.path(), &e))?.is_dir();
                break;
            }
        }
        if !is_dir {
            return Ok(false);
        }
        dir.push(part);
    }
    Ok(true)
}

fn known_scope(m: &Mutation) -> bool {
    !m.touched.is_empty() && m.tree.as_ref().is_none_or(|t| !t.nodes.is_empty())
}
