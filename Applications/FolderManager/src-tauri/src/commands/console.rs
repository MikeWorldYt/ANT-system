// Commands behind the address bar's terminals and the custom command list of the Advanced settings.
use super::downloads::base_of;
use super::{off_thread, run_unlocked};
use crate::domain::error::R;
use crate::infra::fs_safe::resolve;
use crate::services::console::{self, Custom};
use crate::services::downloads;
use tauri::AppHandle;

#[tauri::command]
pub async fn console_names() -> R<Vec<String>> {
    off_thread(console::names).await?
}

#[tauri::command]
pub async fn get_custom_commands() -> R<Vec<Custom>> {
    off_thread(console::custom).await?
}

// Only the settings window calls this; no MCP tool and no setting key reaches it.
#[tauri::command]
pub async fn set_custom_commands(list: Vec<Custom>) -> R<()> {
    off_thread(move || console::save(&list)).await?
}

// A native folder carries its root marker first; anything else is a folder of the storage, and no parts mean its root.
#[tauri::command]
pub async fn run_console_command(app: AppHandle, name: String, rel_parts: Vec<String>) -> R<()> {
    if let Some((root, below)) = downloads::split_root(&rel_parts) {
        let (base, below) = (base_of(&app, root)?, below.to_vec());
        return off_thread(move || console::run(&name, &downloads::path_of(&base, &below)?)).await?;
    }
    // A terminal only starts in the folder, so it never waits behind a long paste or move.
    run_unlocked(app, move |_, root| console::run(&name, &resolve(root, &rel_parts)?)).await
}
