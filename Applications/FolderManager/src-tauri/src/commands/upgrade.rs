// Commands of the one-time support nodes upgrade: the checks and the final root move.
use tauri::AppHandle;

use super::{run_locked, run_unlocked};
use crate::domain::error::R;
use crate::services::debug_log::valid_stamp;
use crate::services::migrate_names::{plan_legacy_names, Plan};
use crate::services::mutations::{apply_legacy_names, can_undo_legacy_names, undo_legacy_names, ApplyReport};
use crate::services::upgrade::{self, ExtraReview, SupportCheck};

#[tauri::command]
pub async fn check_support_upgrade(app: AppHandle) -> R<SupportCheck> {
    run_locked(app, upgrade::check_support_upgrade).await
}

#[tauri::command]
pub async fn check_extra_reviews(app: AppHandle) -> R<Vec<ExtraReview>> {
    run_unlocked(app, |_, root| upgrade::extra_reviews(root)).await
}

#[tauri::command]
pub async fn finish_support_upgrade(app: AppHandle, stamp: String) -> R<Vec<String>> {
    run_locked(app, move |root| {
        if !valid_stamp(&stamp) {
            return Err(crate::domain::error::FmError::Internal { message: format!("Invalid backup stamp {stamp}") });
        }
        upgrade::finish_support_upgrade(root, &stamp)
    })
    .await
}

#[tauri::command]
pub async fn migrate_names_plan(app: AppHandle) -> R<Plan> {
    run_unlocked(app, |_, root| plan_legacy_names(root)).await
}

#[tauri::command]
pub async fn migrate_names_apply(app: AppHandle, rel_parts: Option<Vec<Vec<String>>>) -> R<ApplyReport> {
    run_locked(app, move |root| apply_legacy_names(root, rel_parts.as_deref())).await
}

#[tauri::command]
pub async fn migrate_names_can_undo(app: AppHandle) -> R<bool> {
    run_unlocked(app, |_, root| Ok(can_undo_legacy_names(root))).await
}

#[tauri::command]
pub async fn migrate_names_undo(app: AppHandle) -> R<Vec<String>> {
    run_locked(app, undo_legacy_names).await
}
