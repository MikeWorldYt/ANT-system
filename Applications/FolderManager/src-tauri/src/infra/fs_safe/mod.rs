// Guards every disk change: name validation, paths kept inside the storage, atomic writes and an undo journal.
mod journal;
mod lock;
mod lock_os;
mod pin;
mod recheck;
mod validate;

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::domain::error::{FmError, R};

pub(crate) use journal::{rename_no_replace, Journal};
pub(crate) use lock::{clear_stale, is_busy, StorageLock, LOCK_FILE};
pub(crate) use pin::{pin_above, pin_into, pin_links, LinkPin};
pub(crate) use recheck::recheck_links;
pub(crate) use validate::{
    is_link, join_rel, redirects, resolve, same_name, validate_component,
};

static TMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

pub fn io_err(op: &str, path: &std::path::Path, e: &std::io::Error) -> FmError {
    FmError::Io {
        op: op.to_string(),
        path: path.display().to_string(),
        message: e.to_string(),
        os_code: e.raw_os_error(),
    }
}

// Lists a folder lazily; the folder and each of its entries report a failure under the same operation.
pub fn dir_entries<'a>(dir: &'a std::path::Path, op: &'a str) -> R<impl Iterator<Item = R<std::fs::DirEntry>> + 'a> {
    let entries = std::fs::read_dir(dir).map_err(|e| io_err(op, dir, &e))?;
    Ok(entries.map(move |entry| entry.map_err(|e| io_err(op, dir, &e))))
}

pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> R<()> {
    write_atomic_io(path, bytes).map_err(|e| io_err("write file", path, &e))
}

pub fn write_atomic_io(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // A per-process, per-call name keeps two writers from sharing one temp file.
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".{name}.{}-{n}.tmp", std::process::id()));
    let written = (|| {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if written.is_err() {
        // The write error is what gets reported; a leftover tmp file is only clutter.
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn write_atomic_uses_a_unique_temp_name_and_leaves_nothing_behind() {
        let dir = TempDir::new("atomic");
        let target = dir.path().join("Tree.yaml");
        fs::create_dir(dir.path().join(".Tree.yaml.tmp")).unwrap();
        write_atomic(&target, b"one").unwrap();
        write_atomic(&target, b"two").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "two");
        let mut left: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, [".Tree.yaml.tmp", "Tree.yaml"]);
    }
}
