// Deletions wait in the storage's hidden .ant-trash for two hours, so Ctrl+Z can put them back; then, or when the app closes, they go to the Recycle Bin.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::domain::config::TRASH_DIR;
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{io_err, pin_above, pin_into, pin_links, recheck_links, resolve};
use crate::services::ops_log;

pub const HOLD: Duration = Duration::from_secs(2 * 60 * 60);
const ORIGIN: &str = "origin.txt";

fn trash(root: &Path) -> PathBuf {
    root.join(TRASH_DIR)
}

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or_default()
}

// Each deletion gets a folder named for its time, holding the item and the path it came from.
pub fn hold(root: &Path, path: &Path) -> Result<(), String> {
    let held = hold_in(root, path);
    ops_log::outcome(root, "delete (held for Ctrl+Z)", &ops_log::rel(root, path), &held);
    held
}

fn hold_in(root: &Path, path: &Path) -> Result<(), String> {
    let rel = path.strip_prefix(root).map_err(|_| format!("{} is outside the storage", path.display()))?;
    let name = path.file_name().ok_or_else(|| format!("{} has no name", path.display()))?;
    let bin = trash(root);
    let fresh = !bin.exists();
    let entry = (0..)
        .map(|n| bin.join(format!("{}-{n}", now_ms())))
        .find(|p| !p.exists())
        .ok_or("no free name in the trash")?;
    pin_links(root, &entry).and_then(|_pin| fs::create_dir_all(&entry).map_err(|e| io_err("create the trash entry", &entry, &e))).map_err(|e| e.to_string())?;
    if fresh {
        crate::infra::storage::db::hide(&bin);
    }
    pin_into(root, &entry).and_then(|_pin| fs::write(entry.join(ORIGIN), rel.to_string_lossy().as_bytes()).map_err(|e| io_err("note the origin", &entry, &e))).map_err(|e| e.to_string())?;
    // The item may itself be a link, which goes to the trash as it is; the entry is released before a failed one is cleared.
    let pins = pin_into(root, &entry).and_then(|to| pin_above(root, path).map(|from| (to, from))).map_err(|e| e.to_string())?;
    let moved = fs::rename(path, entry.join(name));
    drop(pins);
    if let Err(e) = moved {
        if let Err(r) = fs::remove_dir_all(&entry) {
            eprintln!("Could not remove the empty trash entry {}: {r}", entry.display());
        }
        drop_if_empty(root);
        return Err(io_err("move to the trash", path, &e).to_string());
    }
    Ok(())
}

// An empty .ant-trash is clutter, so whatever empties it removes it; a missing or non-empty one is left alone.
fn drop_if_empty(root: &Path) {
    let bin = trash(root);
    match fs::read_dir(&bin) {
        Ok(mut it) => {
            if it.next().is_none() {
                if let Err(e) = fs::remove_dir(&bin) {
                    eprintln!("Could not remove the empty trash {}: {e}", bin.display());
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => eprintln!("Could not inspect the trash {}: {e}", bin.display()),
    }
}

struct Entry {
    dir: PathBuf,
    item: PathBuf,
    origin: String,
    held_ms: u128,
}

// origin.txt sits in a storage that may be crafted, so every part is checked before anything moves.
fn origin_path(root: &Path, origin: &str) -> R<PathBuf> {
    let parts: Vec<String> = origin.split(['/', '\\']).map(String::from).collect();
    resolve(root, &parts)
}

fn entries(root: &Path) -> Vec<Entry> {
    let mut found: Vec<Entry> = fs::read_dir(trash(root))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let dir = e.path();
            let held_ms = e.file_name().to_string_lossy().split('-').next()?.parse().ok()?;
            let origin = fs::read_to_string(dir.join(ORIGIN)).ok()?.trim().to_string();
            let item = fs::read_dir(&dir).ok()?.flatten().map(|f| f.path()).find(|p| p.file_name().is_some_and(|n| n != ORIGIN))?;
            Some(Entry { dir, item, origin, held_ms })
        })
        .collect();
    found.sort_by_key(|e| e.held_ms);
    found
}

pub fn pending(root: &Path) -> usize {
    entries(root).len()
}

// The newest deletion goes back where it was; its parent folder is made again if it went too.
pub fn undo_last(root: &Path) -> R<Option<PathBuf>> {
    let Some(last) = entries(root).pop() else { return Ok(None) };
    let origin = origin_path(root, &last.origin)?;
    recheck_links(root, &last.dir)?;
    if origin.exists() {
        return Err(FmError::Internal { message: format!("{} already exists, so the deleted item was not put back", origin.display()) });
    }
    if let Some(parent) = origin.parent() {
        pin_links(root, parent).and_then(|_pin| fs::create_dir_all(parent).map_err(|e| io_err("make the folder again", parent, &e)))?;
    }
    // The trash entry is released before it is cleared away.
    let pins = (pin_above(root, &last.item)?, pin_links(root, &origin)?);
    let back = fs::rename(&last.item, &origin);
    drop(pins);
    ops_log::outcome(root, "restore (Ctrl+Z)", &ops_log::rel(root, &origin), &back);
    back.map_err(|e| io_err("put back from the trash", &last.item, &e))?;
    if let Err(e) = fs::remove_dir_all(&last.dir) {
        eprintln!("Could not remove the trash entry {}: {e}", last.dir.display());
    }
    drop_if_empty(root);
    Ok(Some(origin))
}

// Sends held items older than `older_than` (every item when None) to the Recycle Bin; one that will not go stays for the next pass.
pub fn flush(root: &Path, older_than: Option<Duration>, recycle: impl FnOnce(&[PathBuf]) -> Vec<Result<(), String>>) -> Vec<String> {
    let limit = older_than.map(|d| now_ms().saturating_sub(d.as_millis()));
    let mut failures = Vec::new();
    let mut pins = Vec::new();
    // A trash folder swapped for a link would hand the Recycle Bin items from outside the storage, so each entry stays held until the shell is done.
    let due: Vec<Entry> = entries(root)
        .into_iter()
        .filter(|e| limit.is_none_or(|l| e.held_ms <= l))
        .filter(|e| match pin_above(root, &e.item) {
            Ok(pin) => {
                pins.push(pin);
                true
            }
            Err(why) => {
                failures.push(format!("{}: {why}", e.item.display()));
                false
            }
        })
        .collect();
    // The whole batch goes in one call, which answers item by item.
    let results = recycle(&due.iter().map(|e| e.item.clone()).collect::<Vec<_>>());
    drop(pins);
    for (e, sent) in due.into_iter().zip(results) {
        ops_log::outcome(root, "to Recycle Bin", &e.origin.replace('\\', "/"), &sent);
        match sent {
            Ok(()) => {
                if let Err(r) = fs::remove_dir_all(&e.dir) {
                    failures.push(format!("{}: {r}", e.dir.display()));
                }
            }
            Err(why) => failures.push(format!("{}: {why}", e.item.display())),
        }
    }
    drop_if_empty(root);
    failures
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn a_held_item_comes_back_and_a_flushed_one_goes_to_the_recycler() {
        let dir = TempDir::new("held-trash");
        let root = dir.path();
        fs::create_dir_all(root.join("100.A/01.B")).unwrap();
        fs::write(root.join("100.A/01.B/x.txt"), "x").unwrap();
        hold(root, &root.join("100.A/01.B")).unwrap();
        assert!(!root.join("100.A/01.B").exists());
        assert_eq!(pending(root), 1);
        assert_eq!(undo_last(root).unwrap(), Some(root.join("100.A/01.B")));
        assert!(root.join("100.A/01.B/x.txt").is_file());
        assert_eq!(pending(root), 0);

        hold(root, &root.join("100.A/01.B/x.txt")).unwrap();
        let sent = std::cell::RefCell::new(Vec::new());
        assert!(flush(root, Some(HOLD), |items| items.iter().map(|p| { sent.borrow_mut().push(p.to_path_buf()); Ok(()) }).collect()).is_empty());
        assert!(sent.borrow().is_empty(), "a fresh deletion waits out the hold");
        assert!(flush(root, None, |items| items.iter().map(|p| { sent.borrow_mut().push(p.to_path_buf()); fs::remove_file(p).map_err(|e| e.to_string()) }).collect()).is_empty());
        assert_eq!(sent.borrow().len(), 1);
        assert_eq!(pending(root), 0);
        assert_eq!(undo_last(root).unwrap(), None);
        assert!(!root.join(TRASH_DIR).exists(), "an emptied trash removes itself");
    }

    fn crafted_entry(root: &Path, origin: &str) -> PathBuf {
        let entry = root.join(TRASH_DIR).join("1-0");
        fs::create_dir_all(&entry).unwrap();
        fs::write(entry.join(ORIGIN), origin).unwrap();
        fs::write(entry.join("payload.txt"), "x").unwrap();
        entry
    }

    #[test]
    fn undo_refuses_origins_that_traverse_or_are_absolute_or_reserved() {
        let dir = TempDir::new("held-trash-crafted");
        let outside = TempDir::new("held-trash-outside");
        let absolute = outside.path().join("payload.txt").to_string_lossy().into_owned();
        let cases = ["../escaped.txt", "100.A/../../escaped.txt", "100.A\\..\\..\\escaped.txt", "/escaped.txt", "C:\\escaped.txt", absolute.as_str(), "", "100.A/CON", ".ant-trash/x"];
        for bad in cases {
            let root = dir.path();
            let entry = crafted_entry(root, bad);
            let err = undo_last(root).unwrap_err();
            assert!(matches!(err, FmError::InvalidPath { .. }), "{bad:?} gave {err:?}");
            assert!(entry.join("payload.txt").is_file(), "{bad:?} moved the payload");
            fs::remove_dir_all(&entry).unwrap();
        }
        assert!(!dir.path().parent().unwrap().join("escaped.txt").exists());
        assert!(!outside.path().join("payload.txt").exists());
    }

    #[cfg(windows)]
    #[test]
    fn a_trash_swapped_for_a_junction_is_neither_undone_nor_flushed() {
        let dir = TempDir::new("held-trash-junction");
        let outside = TempDir::new("held-trash-junction-outside");
        let root = dir.path();
        let entry = crafted_entry(outside.path(), "100.A/payload.txt");
        let trash = root.join(TRASH_DIR);
        if !crate::test_support::junction(&trash, &outside.path().join(TRASH_DIR)) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        let err = undo_last(root).unwrap_err();
        assert!(matches!(err, FmError::InvalidPath { .. }), "{err:?}");
        assert!(!root.join("100.A").exists());
        let mut sent = Vec::new();
        let failures = flush(root, None, |items| {
            sent.extend_from_slice(items);
            items.iter().map(|_| Ok(())).collect()
        });
        assert!(sent.is_empty() && failures.len() == 1, "{sent:?} {failures:?}");
        assert!(entry.join("payload.txt").is_file());
        fs::remove_dir(&trash).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_trash_swapped_for_a_junction_holds_nothing() {
        let dir = TempDir::new("held-trash-hold-junction");
        let outside = TempDir::new("held-trash-hold-junction-outside");
        let root = dir.path();
        fs::create_dir_all(root.join("100.A")).unwrap();
        let trash = root.join(TRASH_DIR);
        if !crate::test_support::junction(&trash, outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        assert!(hold(root, &root.join("100.A")).is_err());
        assert!(root.join("100.A").is_dir());
        assert!(crate::test_support::names(outside.path()).is_empty());
        fs::remove_dir(&trash).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_due_entry_stays_held_while_the_recycle_bin_takes_it() {
        let dir = TempDir::new("held-trash-held");
        let root = dir.path();
        fs::create_dir_all(root.join("100.A")).unwrap();
        fs::write(root.join("100.A/x.txt"), "x").unwrap();
        hold(root, &root.join("100.A/x.txt")).unwrap();
        let trash = root.join(TRASH_DIR);
        let failures = flush(root, None, |items| {
            items.iter().map(|p| {
                assert!(fs::rename(p.parent().unwrap(), trash.join("swapped")).is_err());
                fs::remove_file(p).map_err(|e| e.to_string())
            }).collect()
        });
        assert!(failures.is_empty(), "{failures:?}");
        assert!(!trash.exists());
    }

    #[test]
    fn undo_restores_a_valid_nested_origin_written_with_either_separator() {
        let dir = TempDir::new("held-trash-valid");
        let root = dir.path();
        for origin in ["100.A/01.B/payload.txt", "100.A\\01.B\\payload.txt"] {
            let entry = crafted_entry(root, origin);
            assert_eq!(undo_last(root).unwrap(), Some(root.join("100.A").join("01.B").join("payload.txt")));
            assert!(root.join("100.A/01.B/payload.txt").is_file());
            assert!(!entry.exists());
            fs::remove_dir_all(root.join("100.A")).unwrap();
        }
    }

    #[test]
    fn undoing_the_last_held_item_removes_the_trash() {
        let dir = TempDir::new("held-trash-undo");
        let root = dir.path();
        fs::create_dir_all(root.join("100.A")).unwrap();
        hold(root, &root.join("100.A")).unwrap();
        assert!(root.join(TRASH_DIR).is_dir());
        undo_last(root).unwrap();
        assert!(!root.join(TRASH_DIR).exists());
        fs::create_dir_all(root.join(TRASH_DIR).join("keep")).unwrap();
        assert!(flush(root, None, |items| items.iter().map(|_| Ok(())).collect()).is_empty());
        assert!(root.join(TRASH_DIR).join("keep").is_dir(), "a non-empty trash stays");
    }
}
