// Shows an agent's copy, move or delete in the app's transfer window: the work runs here, its numbers go over the UI bridge and the user's pause or cancel comes back.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::Value;

use super::Server;
use crate::commands::transfer::{recycle_tracked, recycle_tracked_all};
use crate::domain::error::{FmError, R};
use crate::services::bridge::{client, UiCall};
use crate::services::transfer;

const TICK: Duration = Duration::from_millis(250);
const CANCELLED: &str = "The user cancelled this transfer in the Folder Manager window. Items already placed or removed stay as they are; do not try it again unless the user asks.";

struct Link {
    file: PathBuf,
    root: PathBuf,
    // The id the app gave the card; this process's own id for the same job names the numbers.
    shown: u64,
}

impl Link {
    fn send(&self, call: UiCall) -> Result<Value, String> {
        client::send(&self.file, &self.root, call)
    }

    // The reply says what the user pressed, which then acts on this process's copy.
    fn tick(&self, job: u64, cancelled: &AtomicBool) -> Result<(), String> {
        let Some(progress) = transfer::snapshot(job) else { return Ok(()) };
        let state = self.send(UiCall::TransferTick { id: self.shown, progress })?;
        transfer::set_paused(job, state["paused"] == true);
        if state["cancelled"] == true {
            cancelled.store(true, Ordering::Relaxed);
            transfer::cancel(job);
        }
        Ok(())
    }
}

struct Window {
    link: Arc<Link>,
    job: u64,
    cancelled: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    ticker: JoinHandle<()>,
}

impl Window {
    fn open(link: Link, job: u64) -> Self {
        let link = Arc::new(link);
        let (cancelled, stop) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (sender, flag, done) = (link.clone(), cancelled.clone(), stop.clone());
        let ticker = thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                if let Err(e) = sender.tick(job, &flag) {
                    crate::log_error!("MCP: the transfer window stopped answering: {e}");
                    // A pause nobody can lift any more must not hold the work.
                    transfer::set_paused(job, false);
                    return;
                }
                thread::park_timeout(TICK);
            }
        });
        Self { link, job, cancelled, stop, ticker }
    }

    // True when the user cancelled; the last numbers go before the end, so the window closes on what was done.
    fn close(self) -> bool {
        self.stop.store(true, Ordering::Relaxed);
        self.ticker.thread().unpark();
        if self.ticker.join().is_err() {
            crate::log_error!("MCP: the transfer window thread failed");
        }
        if let Err(e) = self.link.tick(self.job, &self.cancelled) {
            crate::log_error!("MCP: the transfer window missed the last numbers: {e}");
        }
        if let Err(e) = self.link.send(UiCall::TransferEnd { id: self.link.shown }) {
            crate::log_error!("MCP: the transfer window was not told the end: {e}");
        }
        self.cancelled.load(Ordering::Relaxed)
    }
}

impl Server {
    pub(super) fn transferring_into<T>(&self, root: &Path, verb: &str, sources: &[PathBuf], destination: &[String], run: impl FnOnce() -> R<T>) -> R<T> {
        self.transferring(root, verb, sources, &transfer::place_name(root, destination), false, run)
    }

    pub(super) fn deleting<T>(&self, root: &Path, targets: &[PathBuf], run: impl FnOnce() -> R<T>) -> R<T> {
        self.transferring(root, "Deleting", targets, "Recycle Bin", true, run)
    }

    pub(super) fn recycle_tracked(&self, path: &Path) -> Result<(), String> {
        recycle_tracked(path, self.recycle)
    }

    pub(super) fn recycle_tracked_all(&self, base: &Path, paths: &[PathBuf]) -> Result<(), String> {
        recycle_tracked_all(paths, |batch| crate::services::native_guard::recycle_checked(base, batch, self.recycle_all))
    }

    // Without the app running the work goes on silently; with it, a cancel in the window stops the work and comes back as a refusal.
    pub(super) fn transferring<T>(&self, root: &Path, verb: &str, sources: &[PathBuf], to: &str, per_item: bool, run: impl FnOnce() -> R<T>) -> R<T> {
        let Ok(file) = self.bridge.as_ref() else { return run() };
        let started = client::send(file, root, UiCall::TransferStart { verb: verb.to_string(), to: to.to_string() }).and_then(|reply| reply["id"].as_u64().ok_or_else(|| "the app named no card for it".to_string()));
        let shown = match started {
            Ok(id) => id,
            Err(e) => {
                if e != client::NOT_RUNNING {
                    crate::log_error!("MCP: no transfer window: {e}");
                }
                return run();
            }
        };
        let link = Link { file: file.clone(), root: root.to_path_buf(), shown };
        let job = transfer::begin_as(verb, sources, to, per_item).bind();
        let window = Window::open(link, job.id());
        let result = run();
        let cancelled = window.close();
        drop(job);
        if cancelled {
            return Err(FmError::Internal { message: CANCELLED.to_string() });
        }
        result
    }
}
