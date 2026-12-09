// Opens a folder of the storage in the file manager the operating system uses by default.
use std::path::Path;
use std::process::Command;

use serde_yaml::Mapping;
use tauri::AppHandle;

use super::run_locked;
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::resolve;
use crate::services::tree::review_links;
use crate::services::tree::tree_store;

// Each system has its own launcher for its default file manager.
#[cfg(windows)]
pub(super) fn launcher(dir: &Path) -> Command {
    let mut cmd = crate::platform::windows::system::system_command("explorer.exe");
    // Explorer falls back to Documents when the path mixes forward slashes.
    cmd.arg(dir.to_string_lossy().replace('/', "\\"));
    cmd
}

// Opens the parent folder in Explorer with the item selected; /select needs its path raw, as Explorer parses the quotes itself.
#[cfg(windows)]
pub(super) fn revealer(path: &Path) -> Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = crate::platform::windows::system::system_command("explorer.exe");
    cmd.raw_arg(format!("/select,\"{}\"", path.to_string_lossy().replace('/', "\\")));
    cmd
}

#[cfg(target_os = "macos")]
pub(super) fn launcher(dir: &Path) -> Command {
    let mut cmd = Command::new("open");
    cmd.arg(dir);
    cmd
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn launcher(dir: &Path) -> Command {
    let mut cmd = Command::new("xdg-open");
    cmd.arg(dir);
    cmd
}

pub(super) fn start(cmd: &mut Command, what: &str) -> R<()> {
    cmd.spawn().map(|_| ()).map_err(|e| FmError::Internal { message: format!("Could not {what}: {e}") })
}

// Other systems have no select flag, so the parent folder opens instead.
#[cfg(not(windows))]
pub(super) fn revealer(path: &Path) -> Command {
    launcher(path.parent().unwrap_or(path))
}

// Opens the folder that holds the item, with the item selected, as "here it is".
#[tauri::command]
pub async fn reveal_node(app: AppHandle, rel_parts: Vec<String>) -> R<()> {
    run_locked(app, move |root| {
        let path = resolve(root, &rel_parts)?;
        if !path.exists() {
            return Err(FmError::NotFound { rel_parts });
        }
        start(&mut revealer(&path), "show the folder")
    })
    .await
}

#[tauri::command]
pub async fn open_node(app: AppHandle, rel_parts: Vec<String>) -> R<()> {
    run_locked(app, move |root| {
        // Only a 998.Review link needs the tree to find its owner.
        let data = if review_links::is_link_path(&rel_parts) { tree_store::load(root)? } else { Mapping::new() };
        let dir = match review_links::link_folder(root, &data, &rel_parts)? {
            Some(dir) => dir,
            None => resolve(root, &rel_parts)?,
        };
        // Files open with the system's default app, folders in the file manager.
        if !dir.exists() {
            return Err(FmError::NotFound { rel_parts });
        }
        start(&mut launcher(&dir), "open the folder")
    })
    .await
}
