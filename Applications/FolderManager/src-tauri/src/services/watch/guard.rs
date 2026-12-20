// Single-instance guard of `--watch`, kept outside the storage so no open file blocks renaming it.
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::io_err;
use crate::infra::storage::db::hash;

// Must match `identifier` in tauri.conf.json, so the guard sits in the same folder as the app's local data.
const APP_ID: &str = "com.mikeworldyt.foldermanager";

// The headless mode has no AppHandle, so this mirrors Tauri's app_local_data_dir from the environment.
pub(crate) fn local_data_dir() -> R<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share")))
    };
    let base = base.ok_or_else(|| FmError::Internal { message: "No local app data folder found".to_string() })?;
    Ok(base.join(APP_ID))
}

pub(super) fn guard_dir() -> R<PathBuf> {
    Ok(local_data_dir()?.join("watch"))
}

// Windows paths ignore case, so two spellings of one storage must share one key.
pub(crate) fn storage_key(root: &Path) -> String {
    let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let text = canonical.to_string_lossy();
    hash(&if cfg!(windows) { text.to_lowercase() } else { text.into_owned() })
}

pub(super) fn guard_name(root: &Path) -> String {
    format!("watch-{}.lock", storage_key(root))
}

// An OS file lock dies with the process, so a crashed watcher never leaves a stale guard behind.
pub(super) fn acquire(dir: &Path, root: &Path) -> R<File> {
    std::fs::create_dir_all(dir).map_err(|e| io_err("create folder", dir, &e))?;
    let path = dir.join(guard_name(root));
    let file = OpenOptions::new().write(true).create(true).truncate(false).open(&path).map_err(|e| io_err("open watch guard", &path, &e))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(FmError::Io {
            op: "lock watch guard".to_string(),
            path: path.display().to_string(),
            message: "another watcher is already running for this storage".to_string(),
            os_code: None,
        }),
        Err(TryLockError::Error(e)) => Err(io_err("lock watch guard", &path, &e)),
    }
}

// One host per user owns the tray and every watch, so a second `--watch` hands its storage over instead.
pub(super) fn host(dir: &Path) -> R<Option<File>> {
    std::fs::create_dir_all(dir).map_err(|e| io_err("create folder", dir, &e))?;
    let path = dir.join("host.lock");
    let file = OpenOptions::new().write(true).create(true).truncate(false).open(&path).map_err(|e| io_err("open watch host", &path, &e))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(io_err("lock watch host", &path, &e)),
    }
}

// The probe holds the lock only for an instant; a `--watch` waiting on it simply retries.
pub(super) fn host_elsewhere(dir: &Path) -> R<bool> {
    Ok(host(dir)?.is_none())
}

const JOIN: &str = "join-";
const LEAVE: &str = "leave-";

fn request_path(dir: &Path, kind: &str, root: &Path) -> PathBuf {
    dir.join(format!("{kind}{}.txt", storage_key(root)))
}

// Written aside and renamed, so the host never reads half a path.
fn put(dir: &Path, kind: &str, root: &Path) -> R<()> {
    std::fs::create_dir_all(dir).map_err(|e| io_err("create folder", dir, &e))?;
    let (path, tmp) = (request_path(dir, kind, root), dir.join(format!("{kind}{}.tmp", storage_key(root))));
    std::fs::write(&tmp, root.to_string_lossy().as_bytes()).map_err(|e| io_err("write watch request", &tmp, &e))?;
    std::fs::rename(&tmp, &path).map_err(|e| io_err("write watch request", &path, &e))
}

fn remove(dir: &Path, kind: &str, root: &Path) -> R<()> {
    let path = request_path(dir, kind, root);
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io_err("remove watch request", &path, &e)),
        _ => Ok(()),
    }
}

pub(super) fn enqueue(dir: &Path, root: &Path) -> R<()> {
    put(dir, JOIN, root)
}

pub(super) fn queued(dir: &Path, root: &Path) -> bool {
    request_path(dir, JOIN, root).is_file()
}

pub(super) fn dequeue(dir: &Path, root: &Path) -> R<()> {
    remove(dir, JOIN, root)
}

pub(super) fn request_leave(dir: &Path, root: &Path) -> R<()> {
    put(dir, LEAVE, root)
}

pub(super) fn cancel_leave(dir: &Path, root: &Path) -> R<()> {
    remove(dir, LEAVE, root)
}

#[cfg(test)]
pub(super) fn leaving(dir: &Path, root: &Path) -> bool {
    request_path(dir, LEAVE, root).is_file()
}

pub(super) fn drain(dir: &Path) -> Vec<PathBuf> {
    take(dir, JOIN)
}

pub(super) fn drain_leaves(dir: &Path) -> Vec<PathBuf> {
    take(dir, LEAVE)
}

fn take(dir: &Path, kind: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut roots = Vec::new();
    for path in entries.flatten().map(|e| e.path()) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !name.starts_with(kind) || !name.ends_with(".txt") {
            continue;
        }
        match std::fs::read_to_string(&path).and_then(|text| std::fs::remove_file(&path).map(|()| text)) {
            Ok(text) => roots.push(PathBuf::from(text)),
            Err(e) => super::log("error", &format!("Watch: request {} not read: {e}", path.display())),
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn the_app_id_matches_the_tauri_identifier() {
        assert!(include_str!("../../../tauri.conf.json").contains(&format!("\"identifier\": \"{APP_ID}\"")));
        assert!(guard_dir().unwrap().ends_with(Path::new(APP_ID).join("watch")));
    }

    #[test]
    fn the_guard_name_is_a_hash_of_the_canonical_root() {
        let dir = TempDir::new("watch-name");
        dir.mkdir("Store");
        let name = guard_name(&dir.path().join("Store"));
        assert_eq!(guard_name(&dir.path().join("Store/../Store")), name);
        assert_ne!(guard_name(dir.path()), name);
        assert!(name.starts_with("watch-") && name.ends_with(".lock") && name.len() == "watch-.lock".len() + 16);
        #[cfg(windows)]
        assert_eq!(guard_name(&dir.path().join("STORE")), name);
    }

    #[test]
    fn the_guard_is_exclusive_and_leaves_the_storage_untouched() {
        let guards = TempDir::new("watch-guards");
        let storage = TempDir::new("watch-guarded");
        let held = acquire(guards.path(), storage.path()).unwrap();
        let busy = acquire(guards.path(), storage.path()).err().unwrap();
        assert!(busy.to_string().contains("another watcher"), "{busy}");
        drop(held);
        drop(acquire(guards.path(), storage.path()).unwrap());
        assert!(std::fs::read_dir(storage.path()).unwrap().next().is_none());
    }

    #[test]
    fn the_host_is_exclusive() {
        let guards = TempDir::new("watch-host");
        let held = host(guards.path()).unwrap().unwrap();
        assert!(host(guards.path()).unwrap().is_none());
        drop(held);
        assert!(host(guards.path()).unwrap().is_some());
    }

    #[test]
    fn requests_are_queued_once_per_storage_and_drained() {
        let guards = TempDir::new("watch-queue");
        let (a, b) = (Path::new(r"D:\Store & Co"), Path::new(r"E:\Other"));
        enqueue(guards.path(), a).unwrap();
        enqueue(guards.path(), a).unwrap();
        enqueue(guards.path(), b).unwrap();
        assert!(queued(guards.path(), a) && queued(guards.path(), b));
        dequeue(guards.path(), b).unwrap();
        dequeue(guards.path(), b).unwrap();
        assert_eq!(drain(guards.path()), vec![a.to_path_buf()]);
        assert!(!queued(guards.path(), a) && drain(guards.path()).is_empty());
    }

    #[test]
    fn leave_requests_are_apart_from_joins_and_can_be_cancelled() {
        let guards = TempDir::new("watch-leave");
        let (a, b) = (Path::new(r"D:\Store & Co"), Path::new(r"E:\Other"));
        enqueue(guards.path(), a).unwrap();
        request_leave(guards.path(), a).unwrap();
        request_leave(guards.path(), b).unwrap();
        cancel_leave(guards.path(), b).unwrap();
        cancel_leave(guards.path(), b).unwrap();
        assert!(leaving(guards.path(), a) && !leaving(guards.path(), b));
        assert_eq!(drain_leaves(guards.path()), vec![a.to_path_buf()]);
        assert!(!leaving(guards.path(), a) && queued(guards.path(), a));
        assert_eq!(drain(guards.path()), vec![a.to_path_buf()]);
    }

    #[test]
    fn a_host_is_seen_only_while_another_holds_its_lock() {
        let guards = TempDir::new("watch-host-probe");
        assert!(!host_elsewhere(guards.path()).unwrap());
        let held = host(guards.path()).unwrap().unwrap();
        assert!(host_elsewhere(guards.path()).unwrap());
        drop(held);
        assert!(!host_elsewhere(guards.path()).unwrap());
    }
}
