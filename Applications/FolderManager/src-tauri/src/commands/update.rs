// Update commands: the version check, the skipped version kept in the storage, and the hand-off to the updater.
use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::AppHandle;

use super::{log_failure, off_thread, run_locked, run_unlocked};
use crate::domain::error::R;
use crate::infra::fs_safe::{io_err, write_atomic_io};
use crate::infra::storage::core_dir::{data_dir, root_file};
use crate::services::updater;

const SKIP_FILE: &str = ".skip_version";

pub(super) fn skip_path(root: &Path) -> PathBuf {
    root_file(root, SKIP_FILE)
}

fn read_skipped(root: &Path) -> R<String> {
    let path = skip_path(root);
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(text.trim().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(io_err("read skipped version", &path, &e)),
    }
}

// A manual check offers the newest version again even after it was skipped.
pub(super) fn skipped_for(root: &Path, manual: bool) -> R<String> {
    if manual {
        return Ok(String::new());
    }
    read_skipped(root)
}

#[derive(Serialize)]
pub struct UpdateInfo {
    current: String,
    latest: String,
}

// The download runs outside the storage lock so a slow network never blocks the tree.
#[tauri::command]
pub async fn check_update(app: AppHandle, manual: bool, beta: bool) -> R<Option<UpdateInfo>> {
    let Some(latest) = off_thread(move || updater::latest_version(beta)).await?? else { return Ok(None) };
    let skipped = run_unlocked(app, move |_, root| skipped_for(root, manual)).await?;
    Ok((latest != skipped).then(|| UpdateInfo { current: updater::CURRENT_VERSION.to_string(), latest }))
}

#[tauri::command]
pub async fn start_update(app: AppHandle, beta: bool) -> R<()> {
    let launched = off_thread(move || updater::launch_updater(beta)).await?;
    log_failure(&launched);
    launched?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub async fn skip_version(app: AppHandle, version: String) -> R<()> {
    run_locked(app, move |root| {
        let path = data_dir(root).join(SKIP_FILE);
        write_atomic_io(&path, version.trim().as_bytes()).map_err(|e| io_err("save skipped version", &path, &e))
    })
    .await
}
