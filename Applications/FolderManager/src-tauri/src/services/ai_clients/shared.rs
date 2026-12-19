// Helpers the file-based AI clients (Claude Desktop, Codex, OpenCode) share: guarded read and write, PATH lookup.
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::{internal, SERVER_NAME};
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{io_err, write_atomic, write_atomic_io};

pub(super) fn read_text(file: &Path) -> R<Option<String>> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_err("read", file, &e)),
    }
}

// The client rewrites its own file, so a change since the read wins and the user's previous file stays in the .bak.
pub(super) fn write_checked(file: &Path, read: Option<&str>, text: &str) -> R<()> {
    if read_text(file)?.as_deref() != read {
        return Err(internal(format!("{} changed while Folder Manager was updating it; nothing was written, try again", file.display())));
    }
    if let Some(previous) = read.filter(|t| !t.trim().is_empty()) {
        let backup = file.with_file_name(format!("{}.bak", file.file_name().unwrap_or_default().to_string_lossy()));
        write_atomic_io(&backup, previous.as_bytes()).map_err(|e| io_err("back up", &backup, &e))?;
    }
    write_atomic(file, text.as_bytes())
}

// Returns the text it parsed too, so a write can tell whether the client changed the file meanwhile.
pub(super) fn read_json(file: &Path, how: &str) -> R<(Map<String, Value>, Option<String>)> {
    let text = read_text(file)?;
    let Some(body) = text.as_deref().filter(|t| !t.trim().is_empty()) else { return Ok((Map::new(), text)) };
    match serde_json::from_str::<Value>(body) {
        Ok(Value::Object(map)) => Ok((map, text)),
        Ok(_) => Err(internal(format!("{} is not a JSON object; it was left untouched", file.display()))),
        Err(e) => Err(internal(format!("{} is not {how} JSON ({e}); it was left untouched", file.display()))),
    }
}

pub(super) fn write_json(file: &Path, read: Option<&str>, config: &Map<String, Value>) -> R<()> {
    write_checked(file, read, &serde_json::to_string_pretty(config).map_err(|e| internal(e.to_string()))?)
}

fn not_object(key: &str, file: &Path) -> FmError {
    internal(format!("\"{key}\" in {} is not an object; it was left untouched", file.display()))
}

// `key` names the object that holds the MCP servers; `how` names the JSON the client accepts in its refusal.
pub(super) fn add_server(dir: &Path, file: &Path, (key, how): (&str, &str), entry: Value) -> R<()> {
    let (mut config, read) = read_json(file, how)?;
    let Value::Object(servers) = config.entry(key).or_insert_with(|| Value::Object(Map::new())) else {
        return Err(not_object(key, file));
    };
    servers.insert(SERVER_NAME.into(), entry);
    fs::create_dir_all(dir).map_err(|e| io_err("create", dir, &e))?;
    write_json(file, read.as_deref(), &config)
}

pub(super) fn remove_server(file: &Path, (key, how): (&str, &str)) -> R<()> {
    let (mut config, read) = read_json(file, how)?;
    let removed = match config.get_mut(key) {
        None => false,
        Some(Value::Object(servers)) => servers.remove(SERVER_NAME).is_some(),
        Some(_) => return Err(not_object(key, file)),
    };
    if removed { write_json(file, read.as_deref(), &config) } else { Ok(()) }
}

pub(super) fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

pub(super) fn find_on_path(names: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).flat_map(|dir| names.iter().map(move |n| dir.join(n))).find(|p| p.is_file())
}

pub(super) fn on_path(names: &[&str]) -> bool {
    find_on_path(names).is_some()
}

pub(super) fn same_exe(a: &str, b: &str) -> bool {
    if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b }
}
