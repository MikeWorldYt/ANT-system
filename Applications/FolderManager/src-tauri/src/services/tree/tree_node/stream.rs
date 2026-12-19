// One level's rows sent in chunks as they are built; the move arrows need the whole level, so they follow once it is read.
use std::path::Path;

use serde::Serialize;
use serde_yaml::Mapping;

use super::actions::mark_moves;
use super::entries::level_entries;
use super::{fill_at, node_of, TreeNode};
use crate::domain::error::R;
use crate::services::listing::in_chunks;
use crate::services::tree::depth;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeMoves {
    pub name: String,
    pub move_up: bool,
    pub move_down: bool,
}

// None when the listing was cancelled before its end.
pub fn stream_children(root: &Path, data: &Mapping, parent: &[String], cancelled: impl Fn() -> bool, send: impl FnMut(Vec<TreeNode>) -> R<()>) -> R<Option<Vec<NodeMoves>>> {
    let limit = depth::limit(root)?;
    let mut folders = Vec::new();
    let build = |entry| {
        let mut node = node_of(root, data, parent, entry, limit)?;
        if !node.file {
            folders.push(node.clone());
        }
        fill_at(root, data, std::slice::from_mut(&mut node), limit)?;
        Ok(node)
    };
    let Some(entries) = level_entries(root, data, parent, limit, &cancelled)? else { return Ok(None) };
    if !in_chunks(entries, cancelled, build, send)? {
        return Ok(None);
    }
    mark_moves(&mut folders);
    Ok(Some(folders.into_iter().map(|n| NodeMoves { move_up: n.actions.move_up, move_down: n.actions.move_down, name: n.name }).collect()))
}
