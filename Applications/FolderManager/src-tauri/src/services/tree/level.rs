// The rows one folder shows, read without the storage lock by the IPC command and the MCP tools alike.
use std::path::Path;

use serde_yaml::Mapping;

use crate::app::storage_session::Storage;
use crate::domain::config::REVIEW_FOLDER;
use crate::domain::error::R;
use crate::infra::fs_safe::validate_component;
use crate::services::tree::tree_node::{build_children, fill_children, NodeMoves, TreeNode};

// The review folder lists links to owners anywhere in the tree; every other level needs only its own branch.
fn level_data(storage: &Storage, root: &Path, rel_parts: &[String]) -> R<Mapping> {
    rel_parts.iter().try_for_each(|part| validate_component(part))?;
    storage.read_store(root, |store| match rel_parts {
        [top] if top.eq_ignore_ascii_case(REVIEW_FOLDER) => store.read(),
        _ => store.read_level(rel_parts),
    })
}

pub fn level(storage: &Storage, root: &Path, rel_parts: &[String]) -> R<(Mapping, Vec<TreeNode>)> {
    let data = level_data(storage, root, rel_parts)?;
    let kids = build_children(root, &data, rel_parts)?;
    Ok((data, kids))
}

pub fn children(storage: &Storage, root: &Path, rel_parts: &[String]) -> R<Vec<TreeNode>> {
    let (data, mut kids) = level(storage, root, rel_parts)?;
    fill_children(root, &data, &mut kids)?;
    Ok(kids)
}

// The same rows as children, sent in chunks; None when the listing was cancelled.
pub fn stream_children(storage: &Storage, root: &Path, rel_parts: &[String], cancelled: impl Fn() -> bool, send: impl FnMut(Vec<TreeNode>) -> R<()>) -> R<Option<Vec<NodeMoves>>> {
    crate::services::tree::tree_node::stream_children(root, &level_data(storage, root, rel_parts)?, rel_parts, cancelled, send)
}
