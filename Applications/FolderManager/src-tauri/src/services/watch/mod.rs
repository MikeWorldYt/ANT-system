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

// Logging must never stop the watcher, so a failed write only reaches stderr.
pub(crate) fn log(level: &str, message: &str) {
    if let Err(e) = debug_log::line(level, message) {
        eprintln!("Debug log: {e}");
    }
}
