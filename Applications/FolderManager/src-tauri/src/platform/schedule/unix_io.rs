// Files and processes the Linux and macOS schedulers are managed through.
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::domain::error::{FmError, R};

pub(super) fn fail(message: String) -> FmError {
    FmError::Internal { message }
}

pub(super) fn home() -> R<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from).ok_or_else(|| fail("HOME is not set".to_string()))
}

pub(super) fn write(path: &Path, text: &str) -> R<()> {
    let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(path, text));
    written.map_err(|e| fail(format!("Could not write {}: {e}", path.display())))
}

pub(super) fn remove(path: &Path) -> R<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(fail(format!("Could not remove {}: {e}", path.display()))),
        _ => Ok(()),
    }
}

pub(super) fn output<S: AsRef<OsStr>>(program: &str, args: &[S]) -> R<Output> {
    Command::new(program).args(args).output().map_err(|e| fail(format!("Could not start {program}: {e}")))
}

pub(super) fn checked<S: AsRef<OsStr>>(program: &str, args: &[S]) -> R<Output> {
    let out = output(program, args)?;
    if out.status.success() {
        return Ok(out);
    }
    Err(fail(format!("{program} failed: {}", String::from_utf8_lossy(&out.stderr).trim())))
}
