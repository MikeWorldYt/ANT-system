// Tree commands: the first load, a refresh that also rebuilds 998.Review, and the children of one folder.
use std::path::Path;

use serde_yaml::Mapping;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager};

use super::{off_thread, review_emitter, run_locked, run_unlocked};
use crate::app::storage_session::Storage;
use crate::services::folder_info::{self, Info};
use crate::services::tree::media;
use crate::domain::model::Copies;
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::resolve;
use crate::services::index::{reindex_data, review_index, Emit};
use crate::services::snapshot::{snapshot_data, snapshot_unindexed};
use crate::services::tree::root_check::{self, RootCheck};
use crate::services::tree::level;
use crate::services::listing::{self, Ticket};
use crate::services::tree::tree_node::{lists_files, NodeMoves, TreeNode, TreeSnapshot};

// Refresh only syncs the database with the disk (renames and review folders are the intake's); a manual one (`full`) also rebuilds the indexes.
pub(super) fn refresh_flow(root: &Path, emit: Emit, rebuild: impl FnOnce(&Path, &Mapping) -> Vec<String>, full: bool) -> R<TreeSnapshot> {
    if full {
        crate::infra::fs_safe::clear_stale(root)?;
    }
    let (tree, data) = snapshot_data(root, Copies::Tail, full)?;
    if full {
        reindex_data(root, emit, &data, rebuild);
    }
    Ok(tree)
}

#[tauri::command]
pub async fn load_tree(app: AppHandle) -> R<TreeSnapshot> {
    let session = app.clone();
    let tree = run_locked(app.clone(), move |root| {
        media::ensure(root)?;
        let tree = snapshot_unindexed(root, Copies::Tail)?;
        session.state::<Storage>().defer_index(root, tree.nodes.clone());
        Ok(tree)
    })
    .await?;
    // Written off the storage lock while the window paints; a search or an edit that comes first settles it itself.
    std::thread::spawn(move || app.state::<Storage>().settle_index_or_log());
    Ok(tree)
}

#[tauri::command]
pub async fn refresh(app: AppHandle, full: bool) -> R<TreeSnapshot> {
    let emitter = app.clone();
    run_locked(app, move |root| {
        refresh_flow(root, &review_emitter(&emitter), review_index::rebuild, full)
    })
    .await
}

#[tauri::command]
pub async fn check_root(app: AppHandle) -> R<RootCheck> {
    run_locked(app, root_check::check_root).await
}

#[tauri::command]
pub async fn list_children(app: AppHandle, rel_parts: Vec<String>) -> R<Vec<TreeNode>> {
    run_unlocked(app, move |storage, root| level::children(storage, root, &rel_parts)).await
}

#[tauri::command]
pub async fn folder_info(app: AppHandle, rel_parts: Vec<String>) -> R<Option<Info>> {
    run_unlocked(app, move |_, root| folder_info::read_info(&resolve(root, &rel_parts)?)).await
}

#[derive(serde::Serialize, Clone)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ListingEvent {
    Batch { nodes: Vec<TreeNode> },
    Done { moves: Vec<NodeMoves> },
}

// Rows arrive in chunks and end with Done; a cancelled listing just stops, since the window has moved on.
#[tauri::command]
pub async fn stream_children(app: AppHandle, request: u32, rel_parts: Vec<String>, on_event: Channel<ListingEvent>) -> R<()> {
    let ticket = Ticket::take(request);
    off_thread(move || {
        let lost = |e: tauri::Error| FmError::Internal { message: format!("Could not send the listed rows: {e}") };
        let send = |nodes| on_event.send(ListingEvent::Batch { nodes }).map_err(lost);
        let cancelled = || ticket.cancelled();
        let moves = match crate::services::downloads::split_root(&rel_parts) {
            Some((root, rest)) => crate::services::downloads::stream(&super::downloads::base_of(&app, root)?, root, rest, cancelled, send)?.then(Vec::new),
            None => {
                let storage = app.state::<Storage>();
                level::stream_children(&storage, &storage.root()?, &rel_parts, cancelled, send)?
            }
        };
        match moves {
            Some(moves) => on_event.send(ListingEvent::Done { moves }).map_err(lost),
            None => Ok(()),
        }
    })
    .await?
}

#[tauri::command]
pub async fn cancel_listing(request: u32) {
    listing::cancel(request);
}

#[derive(serde::Serialize)]
pub struct PdfPage {
    url: String,
    count: u32,
}

// One page at a time, so a long PDF opens at once and each page is drawn only when the user turns to it.
#[tauri::command]
pub async fn pdf_page(app: AppHandle, rel_parts: Vec<String>, page: u32) -> R<Option<PdfPage>> {
    off_thread(move || {
        let path = match super::downloads::system_path(&app, &rel_parts) {
            Some(path) => path?,
            None => resolve(&app.state::<Storage>().root()?, &rel_parts)?,
        };
        Ok(crate::services::preview::pdf_page(&path, page).map(|(count, url)| PdfPage { url, count }))
    })
    .await?
}

// Reads without the storage lock, so a slow shell thumbnail never holds up a change.
#[tauri::command]
pub async fn file_image(app: AppHandle, rel_parts: Vec<String>, large: bool, preview: Option<bool>) -> R<Option<String>> {
    off_thread(move || {
        let root = app.state::<Storage>().root()?;
        // The side panel previews any media the user selects, inside the indexed levels or not.
        if preview == Some(true) {
            return crate::services::preview::preview_image(&resolve(&root, &rel_parts)?);
        }
        let parent = &rel_parts[..rel_parts.len().saturating_sub(1)];
        if !lists_files(parent) {
            return Ok(None);
        }
        crate::services::preview::file_image(&resolve(&root, &rel_parts)?, large)
    })
    .await?
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct FolderSize {
    rel_parts: Vec<String>,
    size: u64,
}

// Each folder's total is emitted as soon as it is walked, so the rows fill in one by one while the call runs; a folder that cannot be resolved or read just never answers, and a newer call stops this one.
#[tauri::command]
pub async fn folder_sizes(app: AppHandle, targets: Vec<Vec<String>>) -> R<()> {
    let ticket = crate::services::folder_size::supersede();
    off_thread(move || {
        let jobs: Vec<(Vec<String>, std::path::PathBuf)> = targets
            .into_iter()
            .filter_map(|rel_parts| {
                let path = match super::downloads::system_path(&app, &rel_parts) {
                    Some(path) => path,
                    None => app.state::<Storage>().root().and_then(|root| resolve(&root, &rel_parts)),
                };
                path.ok().filter(|p| p.is_dir()).map(|p| (rel_parts, p))
            })
            .collect();
        crate::services::folder_size::run(&jobs, ticket, |rel_parts, size| {
            if let Err(e) = app.emit("fm://folder-size", FolderSize { rel_parts: rel_parts.clone(), size }) {
                crate::log_error!("Could not report a folder size: {e}");
            }
        });
    })
    .await
}
