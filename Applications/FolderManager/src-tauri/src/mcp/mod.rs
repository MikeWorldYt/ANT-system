// The `--mcp [storage]` mode: a stdio MCP server that lets an agent read and change the storage through the app's own services.
mod admin;
mod automate;
mod files;
mod gate;
#[cfg(test)]
mod gate_tests;
mod guide;
mod outcomes;
mod placement;
#[cfg(test)]
mod placement_tests;
mod progress;
#[cfg(test)]
mod progress_tests;
mod protocol;
mod retry;
mod schema;
#[cfg(test)]
mod tests;
mod tools;
mod ui;
mod ui_schema;
#[cfg(test)]
mod ui_tests;
mod view;
mod write;
mod write_schema;
#[cfg(test)]
mod write_tests;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use gate::{Gate, CONFIRM_WAIT};
use retry::{Retry, RETRY};
use crate::app::storage_session::Storage;
use crate::domain::error::{FmError, R};
use crate::infra::storage::{known, pointer};
use crate::platform::recycle::{send_many_to_recycle_bin, send_to_recycle_bin};
use crate::services::watch::local_data_dir;

const NO_STORAGE: &str = "No storage given: start the server with `--mcp <storage path>`, or open a storage in Folder Manager once so it is remembered";

pub struct Server {
    storage: Result<Storage, String>,
    recycle: fn(&Path) -> Result<(), String>,
    recycle_all: fn(&[PathBuf]) -> Vec<Result<(), String>>,
    retry: Retry,
    bridge: Result<PathBuf, String>,
    gate: Gate,
    confirm_wait: Duration,
}

impl Server {
    pub fn open(arg: Option<PathBuf>, remembered: impl FnOnce() -> Option<PathBuf>) -> Self {
        let storage = arg.or_else(remembered).map(Storage::resolve).ok_or_else(|| NO_STORAGE.to_string());
        Self { storage, recycle: send_to_recycle_bin, recycle_all: send_many_to_recycle_bin, retry: RETRY, bridge: ui::bridge_file(), gate: Gate::App, confirm_wait: CONFIRM_WAIT }
    }

    fn storage(&self) -> R<&Storage> {
        self.storage.as_ref().map_err(|message| FmError::Internal { message: message.clone() })
    }

    // Reads never take the storage lock, so an agent's read neither waits for nor holds up a change in the app.
    fn read<T: Serialize>(&self, f: impl FnOnce(&Storage, &Path) -> R<T>) -> R<Value> {
        let storage = self.storage()?;
        json(f(storage, &storage.root()?)?)
    }

    // Kept connections would hold ant.db open for as long as the agent's client keeps this process alive, and Windows then refuses the app a rename or restore.
    fn release(&self) {
        if let Ok(storage) = &self.storage {
            storage.close_reader();
        }
    }
}

fn json<T: Serialize>(value: T) -> R<Value> {
    serde_json::to_value(value).map_err(|e| FmError::Internal { message: e.to_string() })
}

fn remembered() -> Option<PathBuf> {
    match local_data_dir() {
        Ok(dir) => pointer::remembered(&dir),
        Err(e) => {
            crate::log_error!("MCP: no remembered storage: {e}");
            None
        }
    }
}

// stdout carries the protocol only, so every message for a person goes to stderr.
pub fn run_headless(arg: Option<OsString>) -> i32 {
    crate::services::settings_trust::seed();
    let server = Server::open(arg.map(PathBuf::from), remembered);
    match server.storage.as_ref().map(Storage::root) {
        Ok(Ok(root)) => {
            eprintln!("MCP: serving {}", root.display());
            // A path given to the server never went through the app's open flow, so it joins the list here.
            if let Err(e) = local_data_dir().map_err(|e| e.to_string()).and_then(|d| known::touch(&known::file(&d), &root).map_err(|e| e.to_string())) {
                crate::log_error!("MCP: could not add the storage to the list: {e}");
            }
        }
        Ok(Err(e)) => crate::log_error!("MCP: {e}"),
        Err(message) => crate::log_error!("MCP: {message}"),
    }
    match protocol::serve(&server, std::io::stdin().lock(), std::io::stdout().lock()) {
        Ok(()) => 0,
        Err(e) => {
            crate::log_error!("MCP: stopped: {e}");
            1
        }
    }
}
