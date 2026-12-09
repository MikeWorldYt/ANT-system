// Says where files can be sorted into projects, and whether a project made there gets a number.
use std::path::Path;

use serde_yaml::Mapping;

use super::locate;
use crate::domain::config::AUTOMATED_TYPES;
use crate::domain::error::{FmError, R};
use crate::domain::names::{is_track_name, support_kind, untracked_parts};
use crate::domain::tree_types::{flags_in, runs_automations, type_base};
use crate::services::tree::depth;
use crate::services::tree::tree_store::{self, get_node, get_type, is_locked_type};

// Past the depth limit the tree holds nothing, so review folders and worknodes are known by name.
fn kind_at(data: &Mapping, rel: &[String], limit: usize) -> String {
    let name = rel.last().map_or("", String::as_str);
    match get_node(data, rel) {
        None if rel.len() > limit && support_kind(name) == Some("REV") => "REV".to_string(),
        None if is_track_name(name) || untracked_parts(name).is_some() => "WKB".to_string(),
        _ => type_base(&get_type(data, rel)).to_string(),
    }
}

// Batch mode opens on every folder that runs automations and on all below it, so the sort works in the same ones.
pub(super) fn check_sortable(root: &Path, data: &Mapping, folder: &[String]) -> R<()> {
    let limit = depth::limit(root)?;
    let runs = |rel: &[String]| runs_automations(&kind_at(data, rel, limit), &get_node(data, rel).map(flags_in).unwrap_or_default());
    if (1..=folder.len()).any(|end| runs(&folder[..end])) {
        return Ok(());
    }
    Err(FmError::InvalidPath { rel_parts: folder.to_vec(), reason: "files are only sorted in folders that run automations".to_string() })
}

// Asked before a run renames anything, with the same refusals the sort itself gives.
pub fn check_sort(root: &Path, folder: &[String]) -> R<()> {
    let mut data = tree_store::load(root)?;
    tree_store::sync_branch(root, &mut data, folder)?;
    check_sortable(root, &data, folder)?;
    if locate(root, &data, folder)?.ghost {
        return Err(FmError::GhostNotAllowed { op: "sort into projects".to_string() });
    }
    Ok(())
}

// A review, screenshot or recording folder takes new projects without a number, at any depth, unless another locked folder sits in between.
pub(crate) fn holds_untracked(root: &Path, data: &Mapping, parent: &[String]) -> R<bool> {
    let limit = depth::limit(root)?;
    let locked = (1..=parent.len()).rev().map(|end| kind_at(data, &parent[..end], limit)).find(|kind| is_locked_type(kind));
    Ok(locked.is_some_and(|kind| AUTOMATED_TYPES.contains(&kind.as_str())))
}

// Beside nodes the id check flags a worknode without a number, and fixing it would break the undo; worknodes and support folders are never checked.
pub(super) fn needs_number(root: &Path, data: &Mapping, folder: &[String]) -> R<bool> {
    let limit = depth::limit(root)?;
    Ok((1..=folder.len()).all(|end| matches!(kind_at(data, &folder[..end], limit).as_str(), "NODE" | "")))
}
