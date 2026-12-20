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
const LEFTOVER_GRACE: Duration = Duration::from_secs(60);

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
            crate::log_error!("Could not remove the empty trash entry {}: {r}", entry.display());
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
                    crate::log_error!("Could not remove the empty trash {}: {e}", bin.display());
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => crate::log_error!("Could not inspect the trash {}: {e}", bin.display()),
    }
}

struct Entry {
    dir: PathBuf,
    item: PathBuf,
    origin: Option<String>,
    held_ms: u128,
}

// origin.txt sits in a storage that may be crafted, so every part is checked before anything moves.
fn origin_path(root: &Path, origin: &str) -> R<PathBuf> {
    let parts: Vec<String> = origin.split(['/', '\\']).map(String::from).collect();
    resolve(root, &parts)
}

// A folder not named by hold is left alone; one of ours without its item is a leftover and is cleared, and one without origin.txt still goes to the Recycle Bin, only Ctrl+Z cannot place it.
fn entries(root: &Path) -> Vec<Entry> {
    let mut found: Vec<Entry> = fs::read_dir(trash(root))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let dir = e.path();
            let held_ms = e.file_name().to_string_lossy().split('-').next()?.parse().ok()?;
            let origin = fs::read_to_string(dir.join(ORIGIN)).ok().map(|o| o.trim().to_string());
            let item = match fs::read_dir(&dir) {
                Ok(it) => it.flatten().map(|f| f.path()).find(|p| p.file_name().is_some_and(|n| n != ORIGIN)),
                Err(why) => {
                    crate::log_error!("Could not read the trash entry {}: {why}", dir.display());
                    return None;
                }
            };
            let Some(item) = item else {
                // A minute's grace keeps an entry that hold is still filling from being cleared under it.
                if held_ms <= cutoff(LEFTOVER_GRACE) {
                    clear_leftover(root, &dir);
                }
                return None;
            };
            Some(Entry { dir, item, origin, held_ms })
        })
        .collect();
    found.sort_by_key(|e| e.held_ms);
    found
}

fn clear_leftover(root: &Path, dir: &Path) {
    crate::log_error!("Removing the trash entry {} that holds no item", dir.display());
    let gone = pin_above(root, dir).map_err(|e| e.to_string()).and_then(|_pin| fs::remove_dir_all(dir).map_err(|e| e.to_string()));
    if let Err(e) = gone {
        crate::log_error!("Could not remove the trash entry {}: {e}", dir.display());
    }
}

fn restorable(root: &Path) -> Vec<Entry> {
    entries(root).into_iter().filter(|e| e.origin.is_some()).collect()
}

pub fn pending(root: &Path) -> usize {
    restorable(root).len()
}

fn cutoff(older_than: Duration) -> u128 {
    now_ms().saturating_sub(older_than.as_millis())
}

// Held past `older_than`: on a drive without a Recycle Bin these stay until the user erases them.
pub fn overdue(root: &Path, older_than: Duration) -> usize {
    let limit = cutoff(older_than);
    entries(root).iter().filter(|e| e.held_ms <= limit).count()
}

// A held link goes as the link itself, never what it points to; Windows removes a directory link with remove_dir.
fn remove_item(item: &Path) -> std::io::Result<()> {
    let kind = item.symlink_metadata()?.file_type();
    if kind.is_symlink() {
        fs::remove_file(item).or_else(|_| fs::remove_dir(item))
    } else if kind.is_dir() {
        fs::remove_dir_all(item)
    } else {
        fs::remove_file(item)
    }
}

// Erases for good what is held past `older_than`, so a deletion still inside its Ctrl+Z window is never lost.
pub fn erase(root: &Path, older_than: Duration) -> (usize, Vec<String>) {
    let limit = cutoff(older_than);
    let mut erased = 0;
    let mut failures = Vec::new();
    for e in entries(root).into_iter().filter(|e| e.held_ms <= limit) {
        let label = e.origin.as_deref().map_or_else(|| e.item.display().to_string(), |o| o.replace('\\', "/"));
        // The item is removed while the folders above it are pinned, so a swapped link cannot point the removal outside the storage.
        let gone = pin_above(root, &e.item).map_err(|why| why.to_string()).and_then(|_pin| remove_item(&e.item).map_err(|why| why.to_string()));
        ops_log::outcome(root, "erase held deletion", &label, &gone);
        match gone {
            Ok(()) => {
                erased += 1;
                if let Err(r) = fs::remove_dir_all(&e.dir) {
                    failures.push(format!("{}: {r}", e.dir.display()));
                }
            }
            Err(why) => failures.push(format!("{}: {why}", e.item.display())),
        }
    }
    drop_if_empty(root);
    (erased, failures)
}

// The newest deletion goes back where it was; its parent folder is made again if it went too.
pub fn undo_last(root: &Path) -> R<Option<PathBuf>> {
    let Some(last) = restorable(root).pop() else { return Ok(None) };
    let origin = origin_path(root, last.origin.as_deref().unwrap_or_default())?;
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
        crate::log_error!("Could not remove the trash entry {}: {e}", last.dir.display());
    }
    drop_if_empty(root);
    Ok(Some(origin))
}

// Sends held items older than `older_than` (every item when None) to the Recycle Bin; one that will not go stays for the next pass.
pub fn flush(root: &Path, older_than: Option<Duration>, recycle: impl FnOnce(&[PathBuf]) -> Vec<Result<(), String>>) -> Vec<String> {
    let limit = older_than.map(cutoff);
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
    // A short answer must not pass for a full one: an item it skipped stays held and is reported.
    if results.len() != due.len() {
        crate::log_error!("The Recycle Bin answered {} of {} held deletions", results.len(), due.len());
    }
    let mut answers = results.into_iter();
    for e in due {
        let sent = answers.next().unwrap_or_else(|| Err("the Recycle Bin gave no answer for it".to_string()));
        let label = e.origin.as_deref().map_or_else(|| format!("{} (origin unknown)", e.item.display()), |o| o.replace('\\', "/"));
        ops_log::outcome(root, "to Recycle Bin", &label, &sent);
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
    fn an_entry_without_origin_is_flushed_and_an_empty_one_is_cleared() {
        let dir = TempDir::new("held-trash-incomplete");
        let root = dir.path();
        let orphan = crafted_entry(root, "100.A/payload.txt");
        fs::remove_file(orphan.join(ORIGIN)).unwrap();
        let empty = root.join(TRASH_DIR).join("2-0");
        fs::create_dir_all(&empty).unwrap();
        assert_eq!(pending(root), 0, "an item with no origin cannot be put back");
        assert!(!empty.exists(), "an old entry with no item is cleared");
        assert_eq!(undo_last(root).unwrap(), None);
        assert!(flush(root, None, |items| items.iter().map(|p| fs::remove_file(p).map_err(|e| e.to_string())).collect()).is_empty());
        assert!(!root.join(TRASH_DIR).exists());
    }

    #[test]
    fn a_short_recycle_answer_keeps_the_unanswered_items() {
        let dir = TempDir::new("held-trash-short");
        let root = dir.path();
        crafted_entry(root, "100.A/payload.txt");
        let second = root.join(TRASH_DIR).join("3-0");
        fs::create_dir_all(&second).unwrap();
        fs::write(second.join(ORIGIN), "100.A/other.txt").unwrap();
        fs::write(second.join("other.txt"), "x").unwrap();
        let failures = flush(root, None, |items| vec![fs::remove_file(&items[0]).map_err(|e| e.to_string())]);
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(second.join("other.txt").is_file());
        assert_eq!(pending(root), 1);
    }

    #[test]
    fn erase_removes_only_deletions_past_the_hold() {
        let dir = TempDir::new("held-trash-erase");
        let root = dir.path();
        fs::create_dir_all(root.join("100.A/01.B")).unwrap();
        fs::write(root.join("100.A/01.B/x.txt"), "x").unwrap();
        let old = crafted_entry(root, "100.A/payload.txt");
        hold(root, &root.join("100.A/01.B")).unwrap();
        assert_eq!(overdue(root, HOLD), 1);
        let (erased, failures) = erase(root, HOLD);
        assert!(erased == 1 && failures.is_empty(), "{erased} {failures:?}");
        assert!(!old.exists());
        assert_eq!(pending(root), 1, "a fresh deletion keeps its Ctrl+Z");
        assert_eq!(undo_last(root).unwrap(), Some(root.join("100.A/01.B")));
        assert!(root.join("100.A/01.B/x.txt").is_file());
        assert!(!root.join(TRASH_DIR).exists());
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
