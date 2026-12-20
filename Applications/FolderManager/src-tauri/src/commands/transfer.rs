// Shows the transfer window for a copy, move or deletion that outlasts a short delay, and sends it progress a few times a second.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
// An agent's process ticks four times a second, so one silent this long has died.
const STALE: Duration = Duration::from_secs(10);

pub(crate) struct Tracked {
    app: AppHandle,
    id: u64,
    stop: Arc<AtomicBool>,
    last: Arc<Mutex<Option<Progress>>>,
    sources: Vec<PathBuf>,
    _job: Job,
}

pub(crate) fn track(app: &AppHandle, sources: &[PathBuf], to: &str, copy: bool) -> Tracked {
    let mut tracked = watch(app, transfer::begin_as(if copy { "Copying" } else { "Moving" }, sources, to, false).bind());
    tracked.sources = sources.to_vec();
    tracked
}

fn send(app: &AppHandle, p: &Progress) {
    if let Err(e) = app.emit(EVENT, p) {
        crate::log_error!("Could not send {EVENT}: {e}");
    }
}

fn watch(app: &AppHandle, job: Job) -> Tracked {
    let id = job.id();
    let stop = Arc::new(AtomicBool::new(false));
    let last = Arc::new(Mutex::new(None));
    let (done, settled, sender) = (stop.clone(), last.clone(), app.clone());
    std::thread::spawn(move || {
        open_window(&sender);
        while !done.load(Ordering::Relaxed) {
            if let Some(p) = transfer::snapshot(id) {
                send(&sender, &p);
            }
            std::thread::sleep(TICK);
        }
        // The final numbers may have gone out before the new window listened; a window that has them ignores the repeat.
        if let Some(p) = settled.lock().unwrap_or_else(|e| e.into_inner()).take() {
            send(&sender, &p);
        }
    });
    Tracked { app: app.clone(), id, stop, last, sources: Vec::new(), _job: job }
}

// The last numbers are sent while the job still exists, so even an instant move shows what it did; they are kept before the watcher is stopped so it can repeat them.
impl Drop for Tracked {
    fn drop(&mut self) {
        if let Some(mut p) = transfer::snapshot(self.id) {
            transfer::settle(&mut p, &self.sources);
            send(&self.app, &p);
            *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
        }
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
pub fn cancel_transfer(id: u64) {
    transfer::cancel(id);
}

#[tauri::command]
pub fn pause_transfer(id: u64, paused: bool) {
    transfer::set_paused(id, paused);
}

// A deletion is one call per item from the window, so the window opens the job around them and closes it after.
static DELETING: Mutex<Vec<Tracked>> = Mutex::new(Vec::new());

#[tauri::command]
pub async fn begin_delete(app: AppHandle, targets: Vec<Vec<String>>) -> R<u64> {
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
        let job = watch(&sender, transfer::begin_as("Deleting", &paths, "Recycle Bin", true).ambient());
        let id = job.id;
        DELETING.lock().unwrap_or_else(|e| e.into_inner()).push(job);
        Ok(id)
    })
    .await?
}

#[tauri::command]
pub fn end_delete(id: u64) {
    DELETING.lock().unwrap_or_else(|e| e.into_inner()).retain(|t| t.id != id);
}

// An agent's transfer runs in its MCP process: this window mirrors the numbers it sends and answers with what the user pressed.
struct Remote {
    tracked: Tracked,
    seen: Instant,
}

static REMOTE: Mutex<Vec<Remote>> = Mutex::new(Vec::new());

pub(crate) fn remote(app: &AppHandle, call: &UiCall) -> Option<Reply> {
    let mut held = REMOTE.lock().unwrap_or_else(|e| e.into_inner());
    // A job left by an MCP process that died ends here, so its card does not stay under way for good.
    held.retain(|r| r.seen.elapsed() < STALE);
    Some(match call {
        UiCall::TransferStart { verb, to } => {
            let tracked = watch(app, transfer::begin_as(verb, &[], to, false));
            let id = tracked.id;
            held.push(Remote { tracked, seen: Instant::now() });
            Ok(json!({ "id": id }))
        }
        UiCall::TransferTick { id, progress } => {
            let Some(shown) = held.iter_mut().find(|r| r.tracked.id == *id) else {
                return Some(Err("No agent transfer is shown".to_string()));
            };
            shown.seen = Instant::now();
            transfer::mirror(*id, progress.clone());
            let (paused, cancelled) = transfer::flags(*id);
            Ok(json!({ "paused": paused, "cancelled": cancelled }))
        }
        UiCall::TransferEnd { id } => {
            held.retain(|r| r.tracked.id != *id);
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
