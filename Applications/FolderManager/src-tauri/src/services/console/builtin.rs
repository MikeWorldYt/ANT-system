// Finds the terminals the built-in commands start, only where they are installed.
use std::env;
use std::path::{Path, PathBuf};

const EXTENSIONS: [&str; 4] = ["exe", "com", "cmd", "bat"];

fn is_file(p: &Path) -> bool {
    // Not exists(): the Windows Terminal alias is a reparse point that exists() can refuse.
    std::fs::symlink_metadata(p).is_ok_and(|m| !m.is_dir())
}

pub fn on_path(name: &str) -> Option<PathBuf> {
    let has_extension = Path::new(name).extension().is_some();
    env::split_paths(&env::var_os("PATH")?).filter(|d| d.is_absolute()).find_map(|dir| {
        if has_extension {
            return Some(dir.join(name)).filter(|p| is_file(p));
        }
        EXTENSIONS.iter().map(|e| dir.join(format!("{name}.{e}"))).find(|p| is_file(p))
    })
}

fn under(var: &str, rest: &str) -> Option<PathBuf> {
    env::var_os(var).filter(|v| !v.is_empty()).map(|v| PathBuf::from(v).join(rest)).filter(|p| is_file(p))
}

fn git_bash() -> Option<PathBuf> {
    // The git.exe on PATH lives in <install>\cmd or <install>\bin.
    let beside = on_path("git.exe").and_then(|g| g.parent()?.parent().map(|d| d.join("git-bash.exe"))).filter(|p| is_file(p));
    beside.or_else(|| ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"].iter().find_map(|v| under(v, r"Git\git-bash.exe"))).or_else(|| under("LOCALAPPDATA", r"Programs\Git\git-bash.exe"))
}

// The executable a built-in command starts, None when this machine does not have it.
pub fn find(name: &str) -> Option<PathBuf> {
    match name {
        "cmd" => under("SystemRoot", r"System32\cmd.exe"),
        "powershell" => under("SystemRoot", r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        "pwsh" => on_path("pwsh.exe").or_else(|| under("ProgramFiles", r"PowerShell\7\pwsh.exe")),
        "wt" => on_path("wt.exe"),
        "git" => git_bash(),
        _ => None,
    }
}

// These make a window of their own; the others get a new console.
pub fn has_own_window(name: &str) -> bool {
    matches!(name, "wt" | "git")
}
