// A Ctrl-drag copies the folder with its contents, then gives every id inside the copy its own tail.
use std::fs;
use std::path::Path;

use serde_yaml::{Mapping, Value};

use super::insert;
use crate::domain::tree_types::META_KEYS;
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{dir_entries, io_err, pin_into, pin_links, redirects};
use crate::services::index::footprint;
use crate::services::mutations::{finish, scope, register_ids, Drift, Mutation};
use crate::services::transfer as progress;
use crate::services::tree::depth;
use crate::services::tree::tree_store;

pub(super) fn copy_folder(
    root: &Path,
    mut data: Mapping,
    (from, to): (&Path, &Path),
    (rel, select): (&[String], Vec<String>),
    mut entry: Mapping,
    (synced, mut warnings): (Drift, Vec<String>),
) -> R<Mutation> {
    let pins = (pin_links(root, from)?, pin_links(root, to)?);
    fs::create_dir(to).map_err(|e| io_err("create folder", to, &e))?;
    let copied = copy_contents(root, from, to, &mut warnings);
    drop(pins);
    if let Err(e) = copied {
        return Err(undo(root, to, e));
    }
    strip_uids(&mut entry);
    let placed = depth::limit(root)
        .and_then(|limit| insert(root, &mut data, rel, entry, limit))
        .and_then(|()| footprint::tail_copy(root, &mut data, rel))
        .and_then(|()| tree_store::save(root, &data));
    if let Err(e) = placed {
        return Err(undo(root, to, e));
    }
    // Folders of the copy that had no .ant folder get theirs, with a fresh id, as after add_node.
    let moved = register_ids(root, &mut data, &mut warnings);
    Ok(finish(root, &data, false, Some(select), warnings, scope(&synced.or_unscoped(moved), vec![rel.to_vec()])))
}

// The copy's tree entry starts without ids; tail_copy then stores the tailed id of every folder that has one.
fn strip_uids(node: &mut Mapping) {
    node.remove("uid");
    for (key, child) in node.iter_mut() {
        if let (Some(name), Value::Mapping(child)) = (key.as_str(), child) {
            if !META_KEYS.contains(&name) {
                strip_uids(child);
            }
        }
    }
}

// Links and junctions are skipped, not followed, so a copy never pulls in folders from outside the storage.
fn copy_contents(root: &Path, from: &Path, to: &Path, warnings: &mut Vec<String>) -> R<()> {
    // Held while this branch fills, so neither it nor a folder above can be swapped for a junction that aims the copy outside the storage.
    let _pin = pin_into(root, to)?;
    for entry in dir_entries(from, "list folder")? {
        let path = entry?.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| io_err("inspect path", &path, &e))?;
        let Some(name) = path.file_name() else { continue };
        let target = to.join(name);
        if redirects(&path, &meta)? {
            warnings.push(format!("{} is a link and was not copied", path.display()));
        } else if meta.is_dir() {
            fs::create_dir(&target).map_err(|e| io_err("create folder", &target, &e))?;
            copy_contents(root, &path, &target, warnings)?;
        } else {
            progress::copy(&path, &target).map_err(|e| io_err("copy file", &path, &e))?;
        }
    }
    Ok(())
}

// The copy's folder was created by this copy, so removing it whole can only take what the copy made.
fn undo(root: &Path, to: &Path, cause: FmError) -> FmError {
    let op = "copy folder".to_string();
    // A parent swapped for a junction meanwhile would aim the removal outside the storage, so it is pinned first.
    match pin_links(root, to).and_then(|_pin| fs::remove_dir_all(to).map_err(|e| io_err("delete folder", to, &e))) {
        Ok(()) => FmError::RolledBack { op, cause: cause.to_string() },
        Err(e) => FmError::Inconsistent { op, cause: cause.to_string(), rollback_errors: vec![e.to_string()] },
    }
}
