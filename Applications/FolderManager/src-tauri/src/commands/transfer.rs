// Shows the transfer window for a copy, move or deletion that outlasts a short delay, and sends it progress a few times a second.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use super::off_thread;
use super::transfer_window::open_window;
use crate::domain::error::R;
use crate::app::storage_session::Storage;

use crate::services::bridge::{Reply, UiCall};
use crate::services::transfer::{self, Job, Progress};

const EVENT: &str = "fm://transfer";
const TICK: Duration = Duration::from_millis(250);
// A job done sooner never opens the window; the main status line already reports it.
const SHOW_DELAY: Duration = Duration::from_millis(400);

pub(crate) struct Tracked {
    app: AppHandle,
    stop: Arc<AtomicBool>,
    last: Arc<Mutex<Option<Progress>>>,
    sources: Vec<PathBuf>,
    _job: Job,
}

pub(crate) fn track(app: &AppHandle, sources: &[PathBuf], to: &str, copy: bool) -> Tracked {
    let mut tracked = watch(app, transfer::begin_as(if copy { "Copying" } else { "Moving" }, sources, to, false));
    tracked.sources = sources.to_vec();
    tracked
}

fn send(app: &AppHandle, p: &Progress) {
    if let Err(e) = app.emit(EVENT, p) {
        eprintln!("Could not send {EVENT}: {e}");
    }
}

fn watch(app: &AppHandle, job: Job) -> Tracked {
    let stop = Arc::new(AtomicBool::new(false));
    let last = Arc::new(Mutex::new(None));
    let (done, settled, sender) = (stop.clone(), last.clone(), app.clone());
    std::thread::spawn(move || {
        std::thread::sleep(SHOW_DELAY);
        if done.load(Ordering::Relaxed) {
            return;
        }
        open_window(&sender);
        while !done.load(Ordering::Relaxed) {
            if let Some(p) = transfer::snapshot() {
                send(&sender, &p);
            }
            std::thread::sleep(TICK);
        }
        // The final numbers may have gone out before the new window listened; a window that has them ignores the repeat.
        if let Some(p) = settled.lock().unwrap_or_else(|e| e.into_inner()).take() {
            send(&sender, &p);
        }
    });
    Tracked { app: app.clone(), stop, last, sources: Vec::new(), _job: job }
}

// The last numbers are sent while the job still exists, so even an instant move shows what it did; they are kept before the watcher is stopped so it can repeat them.
impl Drop for Tracked {
    fn drop(&mut self) {
        if let Some(mut p) = transfer::snapshot() {
            transfer::settle(&mut p, &self.sources);
            send(&self.app, &p);
            *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
        }
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
pub fn cancel_transfer() {
    transfer::cancel();
}

#[tauri::command]
pub fn pause_transfer(paused: bool) {
    transfer::set_paused(paused);
}

// A deletion is one call per item from the window, so the window opens the job around them and closes it after.
static DELETING: Mutex<Option<Tracked>> = Mutex::new(None);

#[tauri::command]
pub async fn begin_delete(app: AppHandle, targets: Vec<Vec<String>>) -> R<()> {
    let sender = app.clone();
    off_thread(move || {
        let root = app.state::<Storage>().root().ok();
        let paths: Vec<PathBuf> = targets
            .iter()
            .filter_map(|rel| match super::downloads::system_path(&app, rel) {
                Some(path) => path.ok(),
                None => root.as_ref().and_then(|r| crate::services::mutations::source_path(r, rel).ok()),
            })
            .collect();
        let job = watch(&sender, transfer::begin_as("Deleting", &paths, "Recycle Bin", true));
        *DELETING.lock().unwrap_or_else(|e| e.into_inner()) = Some(job);
        Ok(())
    })
    .await?
}

#[tauri::command]
pub fn end_delete() {
    DELETING.lock().unwrap_or_else(|e| e.into_inner()).take();
}

// An agent's transfer runs in its MCP process: this window mirrors the numbers it sends and answers with what the user pressed.
static REMOTE: Mutex<Option<Tracked>> = Mutex::new(None);

pub(crate) fn remote(app: &AppHandle, call: &UiCall) -> Option<Reply> {
    let mut held = REMOTE.lock().unwrap_or_else(|e| e.into_inner());
    Some(match call {
        UiCall::TransferStart { verb, to } => {
            // A job left by an MCP process that died is replaced; one of the app's own keeps the window.
            held.take();
            if transfer::snapshot().is_some() {
                return Some(Err("Folder Manager is busy with another transfer".to_string()));
            }
            *held = Some(watch(app, transfer::begin_as(verb, &[], to, false)));
            Ok(Value::Null)
        }
        UiCall::TransferTick { progress } => {
            if held.is_none() {
                return Some(Err("No agent transfer is shown".to_string()));
            }
            transfer::mirror(progress.clone());
            let (paused, cancelled) = transfer::flags();
            Ok(json!({ "paused": paused, "cancelled": cancelled }))
        }
        UiCall::TransferEnd => {
            held.take();
            Ok(Value::Null)
        }
        _ => return None,
    })
}

// Each deleted item reports itself; outside a deletion job this does nothing.
pub(crate) fn recycle_tracked(path: &std::path::Path, recycle: impl Fn(&std::path::Path) -> Result<(), String>) -> Result<(), String> {
    transfer::checkpoint().map_err(|e| e.to_string())?;
    let bytes = transfer::size_of(path);
    recycle(path)?;
    transfer::item_done(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), bytes);
    Ok(())
}

// The batch goes to the Recycle Bin in one call; each item that left reports itself and the first that stayed is the error.
pub(crate) fn recycle_tracked_all(paths: &[std::path::PathBuf], recycle: impl FnOnce(&[std::path::PathBuf]) -> Vec<Result<(), String>>) -> Result<(), String> {
    transfer::checkpoint().map_err(|e| e.to_string())?;
    let sizes: Vec<u64> = paths.iter().map(|p| transfer::size_of(p)).collect();
    let mut failure = None;
    for ((path, bytes), sent) in paths.iter().zip(sizes).zip(recycle(paths)) {
        match sent {
            Ok(()) => transfer::item_done(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), bytes),
            Err(e) => {
                failure.get_or_insert(format!("Could not delete {}: {e}", path.display()));
            }
        }
    }
    failure.map_or(Ok(()), Err)
}
