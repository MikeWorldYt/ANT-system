// Reads and writes OpenCode's global opencode.json, the file it loads MCP servers from.
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::shared::{add_server, home_dir, on_path, read_json, remove_server, same_exe};
use super::{exe_path, internal, AiClient, SERVER_NAME};
use crate::domain::error::R;

const FILES: [&str; 2] = ["opencode.json", "opencode.jsonc"];
const LAYOUT: (&str, &str) = ("mcp", "plain");

fn entry(exe: &str) -> Value {
    json!({ "type": "local", "command": [exe, "--mcp"], "enabled": true })
}

pub(crate) fn config_dir(xdg_config: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    xdg_config.map(|x| x.join("opencode")).or_else(|| home.map(|h| h.join(".config").join("opencode")))
}

fn current_dir() -> Option<PathBuf> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    config_dir(xdg.as_deref(), home_dir().as_deref())
}

// A .jsonc that holds comments fails the JSON parse and is refused, so only an existing file is ever picked over a new opencode.json.
fn config_file(dir: &Path) -> PathBuf {
    FILES.iter().map(|f| dir.join(f)).find(|p| p.is_file()).unwrap_or_else(|| dir.join(FILES[0]))
}

pub(crate) fn connect_in(dir: &Path, exe: &str) -> R<()> {
    add_server(dir, &config_file(dir), LAYOUT, entry(exe))
}

pub(crate) fn disconnect_in(dir: &Path) -> R<()> {
    remove_server(&config_file(dir), LAYOUT)
}

pub(crate) fn is_connected_in(dir: &Path, exe: &str) -> R<bool> {
    let (config, _) = read_json(&config_file(dir), LAYOUT.1)?;
    let command = config.get("mcp").and_then(|s| s.get(SERVER_NAME)).and_then(|e| e.get("command")).and_then(|c| c.get(0)).and_then(Value::as_str);
    Ok(command.is_some_and(|c| same_exe(c, exe)))
}

fn installed_dir() -> Option<PathBuf> {
    current_dir().filter(|d| d.is_dir())
}

// A config the dialog cannot parse must not hide every other client, so it reads as not connected; connect reports the refusal.
pub(super) fn status() -> R<AiClient> {
    let dir = installed_dir();
    let installed = dir.is_some() || on_path(&["opencode.exe", "opencode.cmd"]);
    let file = current_dir().map(|d| config_file(&d));
    let connected = match (&dir, exe_path()) {
        (Some(dir), Ok(exe)) => is_connected_in(dir, &exe).unwrap_or(false),
        _ => false,
    };
    Ok(AiClient { id: "opencode", name: "OpenCode", installed, connected, config_path: file.map(|f| f.display().to_string()), restart_needed: false })
}

fn required_dir() -> R<PathBuf> {
    current_dir().ok_or_else(|| internal("Could not locate the OpenCode config folder"))
}

pub(super) fn connect() -> R<AiClient> {
    connect_in(&required_dir()?, &exe_path()?)?;
    status()
}

pub(super) fn disconnect() -> R<AiClient> {
    disconnect_in(&required_dir()?)?;
    status()
}
