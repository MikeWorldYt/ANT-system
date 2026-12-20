// Drags storage and native-folder items out to Explorer and other apps; storage folders are offered only as a move.
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use serde_yaml::Mapping;
use tauri::{AppHandle, Manager};

use super::{base_of, off_thread, run_unlocked};
use crate::domain::error::{FmError, R};
use crate::domain::tree_types::flags_in;
use crate::domain::config::MAIN_FLAG;
use crate::infra::fs_safe::join_rel;
use crate::services::downloads::{path_of, split_root};
use crate::services::mutations::{self, locate, Target};
use crate::platform::drag_out::{drag_folders, ALLOWED_EFFECTS, FILE_EFFECTS};
use crate::services::tree::tree_node::is_reserved;
use crate::services::tree::tree_store::{self, get_node};

// The disk paths of what is leaving the storage or a native folder, each checked, in the order given, and the drop effects they allow.
pub(super) async fn leaving(app: &AppHandle, targets: Vec<Vec<String>>) -> R<(Vec<PathBuf>, u32)> {
    let (native, stored): (Vec<_>, Vec<_>) = targets.iter().cloned().partition(|t| split_root(t).is_some());
    let stored_paths = if stored.is_empty() {
        Vec::new()
    } else {
        // Only paths are read, so a drag starts while a long paste or move holds the lock.
        run_unlocked(app.clone(), move |_, root| {
            let data = tree_store::load_paths(root, &stored)?;
            stored.iter().map(|target| drag_plan(root, &data, target)).collect::<R<Vec<PathBuf>>>()
        })
        .await?
    };
    let effects = if stored_paths.iter().all(|p| p.is_file()) { FILE_EFFECTS } else { ALLOWED_EFFECTS };
    let native_paths = native.iter().map(|target| native_plan(target, |root| base_of(app, root))).collect::<R<Vec<PathBuf>>>()?;
    let (mut stored_paths, mut native_paths) = (stored_paths.into_iter(), native_paths.into_iter());
    let paths = targets.iter().filter_map(|t| if split_root(t).is_some() { native_paths.next() } else { stored_paths.next() }).collect();
    Ok((paths, effects))
}

#[tauri::command]
pub async fn start_drag_out(app: AppHandle, targets: Vec<Vec<String>>) -> R<u32> {
    let (paths, effects) = leaving(&app, targets).await?;
    let logged = paths.clone();
    let (tx, rx) = mpsc::channel();
    app.run_on_main_thread(move || {
        if tx.send(drag_folders(&paths, effects)).is_err() {
            crate::log_error!("The drag finished after its command was dropped");
        }
    })
    .map_err(|e| FmError::Internal { message: format!("Could not start the drag: {e}") })?;
    // The drag runs a modal loop on the UI thread, so the result is awaited off the async runtime.
    let effect = off_thread(move || rx.recv())
        .await?
        .map_err(|_| FmError::Internal { message: "The drag ended without a result".to_string() })?;
    if let (Ok(root), Ok(done)) = (app.state::<crate::app::storage_session::Storage>().root(), &effect) {
        if *done != 0 {
            let names: Vec<String> = logged.iter().map(|p| crate::services::ops_log::rel(&root, p)).collect();
            crate::services::ops_log::record(&root, if *done & 2 != 0 { "drag out (move)" } else { "drag out (copy)" }, &names.join(", "));
        }
    }
    effect
}

// The native folder itself stays put; only what is inside it can leave.
pub(super) fn native_plan(target: &[String], base: impl Fn(&str) -> R<PathBuf>) -> R<PathBuf> {
    let missing = || FmError::NotFound { rel_parts: target.to_vec() };
    let (root, rest) = split_root(target).filter(|(_, rest)| !rest.is_empty()).ok_or_else(missing)?;
    let path = path_of(&base(root)?, rest)?;
    if path.exists() { Ok(path) } else { Err(missing()) }
}

pub(super) fn drag_plan(root: &Path, data: &Mapping, target: &[String]) -> R<PathBuf> {
    if join_rel(root, target).is_file() {
        return mutations::file_path(root, target);
    }
    let Target { abs, ghost, .. } = locate(root, data, target)?;
    if is_reserved(target) {
        return Err(FmError::Reserved { rel_parts: target.to_vec() });
    }
    if target.len() == 1 || get_node(data, target).map(flags_in).unwrap_or_default().iter().any(|f| f == MAIN_FLAG) {
        return Err(FmError::InvalidPath { rel_parts: target.to_vec(), reason: "main categories cannot be moved".to_string() });
    }
    if ghost {
        return Err(FmError::GhostNotAllowed { op: "drag out".to_string() });
    }
    if !abs.is_dir() {
        return Err(FmError::NotFound { rel_parts: target.to_vec() });
    }
    Ok(abs)
}
