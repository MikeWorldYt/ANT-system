// Reads and writes claude_desktop_config.json, the only file Claude Desktop loads MCP servers from.
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::shared::{add_server, read_json, remove_server, same_exe};
use super::{exe_path, internal, server_entry, AiClient, SERVER_NAME};
use crate::domain::error::R;

const FILE: &str = "claude_desktop_config.json";
const LAYOUT: (&str, &str) = ("mcpServers", "valid");

fn first_dir(parent: &Path, prefix: &str, sub: &[&str]) -> Option<PathBuf> {
    fs::read_dir(parent).ok()?.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(prefix)).map(|e| sub.iter().fold(e.path(), |p, s| p.join(s))).find(|p| p.is_dir())
}

// Newer Store builds keep their data in Claude-Data; older ones virtualize %APPDATA% into the package folder.
pub(crate) fn config_dir(local_app_data: Option<&Path>, app_data: Option<&Path>) -> Option<PathBuf> {
    let store = local_app_data.and_then(|local| first_dir(&local.join("Claude-Data"), "claude_", &[]).or_else(|| first_dir(&local.join("Packages"), "Claude_", &["LocalCache", "Roaming", "Claude"])));
    store.or_else(|| app_data.map(|a| a.join("Claude")))
}

fn current_dir() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
    config_dir(local.as_deref(), roaming.as_deref()).filter(|d| d.is_dir())
}

pub(crate) fn connect_in(dir: &Path, exe: &str) -> R<()> {
    add_server(dir, &dir.join(FILE), LAYOUT, server_entry(exe))
}

pub(crate) fn disconnect_in(dir: &Path) -> R<()> {
    remove_server(&dir.join(FILE), LAYOUT)
}

pub(crate) fn is_connected_in(dir: &Path, exe: &str) -> R<bool> {
    let (config, _) = read_json(&dir.join(FILE), LAYOUT.1)?;
    let command = config.get("mcpServers").and_then(|s| s.get(SERVER_NAME)).and_then(|e| e.get("command")).and_then(Value::as_str);
    Ok(command.is_some_and(|c| same_exe(c, exe)))
}

pub(super) fn status(restart_needed: bool) -> R<AiClient> {
    let dir = current_dir();
    let connected = match &dir {
        Some(dir) => is_connected_in(dir, &exe_path()?)?,
        None => false,
    };
    Ok(AiClient {
        id: "claudeDesktop",
        name: "Claude Desktop",
        installed: dir.is_some(),
        connected,
        config_path: dir.map(|d| d.join(FILE).display().to_string()),
        restart_needed,
    })
}

fn required_dir() -> R<PathBuf> {
    current_dir().ok_or_else(|| internal("Claude Desktop is not installed"))
}

pub(super) fn connect() -> R<AiClient> {
    connect_in(&required_dir()?, &exe_path()?)?;
    status(true)
}

pub(super) fn disconnect() -> R<AiClient> {
    disconnect_in(&required_dir()?)?;
    status(true)
}
