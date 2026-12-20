// Drives the Claude Code CLI, since ~/.claude.json is rewritten by running sessions and must not be edited.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::{exe_path, internal, server_entry, AiClient, SERVER_NAME};
use crate::domain::error::R;
use crate::platform::process::{run_with_timeout, Ran};

// Each CLI call boots Node, so the panel reuses a fresh status instead of asking on every open.
static STATUS_CACHE: Mutex<Option<(Instant, AiClient)>> = Mutex::new(None);
const STATUS_TTL: Duration = Duration::from_secs(15);
const CLI_TIMEOUT: Duration = Duration::from_secs(30);

fn find_cli() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let on_path = std::env::split_paths(&path).flat_map(|dir| [dir.join("claude.exe"), dir.join("claude.cmd")]).find(|p| p.is_file());
    on_path.or_else(|| {
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from)?;
        Some(home.join(".local").join("bin").join("claude.exe")).filter(|p| p.is_file())
    })
}

fn run(cli: &Path, args: &[&str]) -> R<Ran> {
    let mut cmd = Command::new(cli);
    cmd.args(args);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, crate::platform::windows::powershell::CREATE_NO_WINDOW);
    run_with_timeout(&mut cmd, "the Claude Code CLI", None, CLI_TIMEOUT).map_err(internal)
}

fn run_checked(cli: &Path, args: &[&str]) -> R<()> {
    let out = run(cli, args)?;
    if out.status.success() {
        return Ok(());
    }
    let detail = if out.stderr.is_empty() { out.stdout } else { out.stderr };
    Err(internal(format!("claude {} failed: {detail}", args[..2].join(" "))))
}

fn is_connected(cli: &Path) -> R<bool> {
    Ok(run(cli, &["mcp", "get", SERVER_NAME])?.status.success())
}

fn client(cli: Option<&Path>, connected: bool) -> AiClient {
    AiClient {
        id: "claudeCode",
        name: "Claude Code",
        installed: cli.is_some(),
        connected,
        config_path: cli.map(|c| c.display().to_string()),
        restart_needed: false,
    }
}

fn cache(client: AiClient) -> AiClient {
    *STATUS_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), client.clone()));
    client
}

pub(super) fn status() -> R<AiClient> {
    if let Some((at, client)) = STATUS_CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if at.elapsed() < STATUS_TTL {
            return Ok(client.clone());
        }
    }
    let cli = find_cli();
    let connected = match &cli {
        Some(cli) => is_connected(cli)?,
        None => false,
    };
    Ok(cache(client(cli.as_deref(), connected)))
}

pub(super) fn required_cli() -> R<PathBuf> {
    find_cli().ok_or_else(|| internal("Claude Code is not installed"))
}

fn remove(cli: &Path) -> R<()> {
    run_checked(cli, &["mcp", "remove", SERVER_NAME, "-s", "user"])
}

pub(super) fn connect() -> R<AiClient> {
    let cli = required_cli()?;
    *STATUS_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if is_connected(&cli)? {
        remove(&cli)?;
    }
    let json = server_entry(&exe_path()?).to_string();
    run_checked(&cli, &["mcp", "add-json", SERVER_NAME, &json, "-s", "user"])?;
    Ok(cache(client(Some(&cli), is_connected(&cli)?)))
}

pub(super) fn disconnect() -> R<AiClient> {
    let cli = required_cli()?;
    *STATUS_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if is_connected(&cli)? {
        remove(&cli)?;
    }
    Ok(cache(client(Some(&cli), is_connected(&cli)?)))
}
