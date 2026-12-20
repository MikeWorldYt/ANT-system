// Event-driven Storage watching: folder changes on disk update only the affected part of the stored tree.
mod apply;
mod auto_run;
mod downloads;
mod filter;
mod guard;
mod gui;
mod headless;
pub(crate) mod host;
mod targets;
pub(crate) mod tray;
mod watcher;

use std::path::{Path, PathBuf};

use crate::services::debug_log;
use crate::domain::error::R;

pub(crate) use guard::{local_data_dir, storage_key};
pub use downloads::watch_system_folder;
pub use gui::GuiWatch;
pub use headless::run_headless;
pub use watcher::watch;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    pub paths: usize,
    pub full: bool,
    pub skipped: usize,
    pub saved: bool,
    pub folders: Vec<Vec<String>>,
    // A dictionary.md changed, so an open batch mode plans its groups again.
    pub dictionary: bool,
}

pub fn apply_batch(root: &Path, changed: &[PathBuf]) -> R<ApplyReport> {
    apply::apply(root, changed, None)
}

// With no host running there is no watcher to stop, and a request would only wait for a host that drops it.
pub(crate) fn leave(root: &Path) -> R<()> {
    let dir = guard::guard_dir()?;
    if guard::host_elsewhere(&dir)? {
        guard::request_leave(&dir, root)?;
    }
    Ok(())
}

// A leave still pending would stop the watcher right after it is turned back on; the app runs this at every start, so a storage stopped from the tray is watched again then.
pub(crate) fn rejoin(root: &Path) -> R<()> {
    let dir = guard::guard_dir()?;
    guard::cancel_leave(&dir, root)?;
    if guard::host_elsewhere(&dir)? {
        guard::enqueue(&dir, root)?;
    }
    Ok(())
}

// Logging must never stop the watcher, so a failed write only reaches stderr.
pub(crate) fn log(level: &str, message: &str) {
    if let Err(e) = debug_log::line(level, message) {
        eprintln!("Debug log: {e}");
    }
}
