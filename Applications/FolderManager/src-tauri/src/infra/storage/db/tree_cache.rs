// Keeps the parsed tree of each storage a Storage has open, so a load parses ant.db again only after another connection commits.
// PRAGMA data_version on the kept connection moves with every commit made through any other one, in this process or another.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

use serde_yaml::{Mapping, Value};

use super::tree::is_child;
use super::{db_err, db_path, Store, Written};
use crate::domain::error::R;

// Past this many written rows one full read is cheaper than re-reading each.
const PATCH_LIMIT: usize = 256;

struct Kept {
    store: Store,
    file: Option<u64>,
    version: i64,
    tree: Mapping,
    mark: u64,
}

// Keyed by the db file of each served root; any other root is read afresh, so nothing else is left holding its ant.db open.
static SERVED: LazyLock<Mutex<HashMap<PathBuf, Option<Kept>>>> = LazyLock::new(Default::default);
// How many Storages serve each root, so one that leaves does not take the cache from another on the same root.
static USERS: LazyLock<Mutex<HashMap<PathBuf, usize>>> = LazyLock::new(Default::default);
static MARKS: AtomicU64 = AtomicU64::new(0);

// A panic mid-patch may have left a kept tree half-written, so every kept tree is dropped.
fn served() -> MutexGuard<'static, HashMap<PathBuf, Option<Kept>>> {
    SERVED.lock().unwrap_or_else(|poisoned| {
        SERVED.clear_poison();
        let mut served = poisoned.into_inner();
        served.values_mut().for_each(|kept| *kept = None);
        served
    })
}

fn next_mark() -> u64 {
    MARKS.fetch_add(1, Ordering::Relaxed) + 1
}

pub(crate) fn serve(root: &Path) {
    let db = db_path(root);
    let mut users = USERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *users.entry(db.clone()).or_default() += 1;
    served().entry(db).or_insert(None);
}

pub(crate) fn leave(root: &Path) {
    let db = db_path(root);
    let mut users = USERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match users.get_mut(&db) {
        Some(count) if *count > 1 => *count -= 1,
        _ => {
            users.remove(&db);
            served().remove(&db);
        }
    }
}

// Lets go of the kept connection, so the db file can be renamed or replaced; the next load opens it again.
pub(crate) fn close(root: &Path) {
    if let Some(kept) = served().get_mut(&db_path(root)) {
        *kept = None;
    }
}

// Windows refuses to replace or delete a file SQLite holds open, so there only its presence matters.
#[cfg(unix)]
fn file_id(db: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(db).ok().filter(|m| m.is_file()).map(|m| m.ino())
}

#[cfg(not(unix))]
fn file_id(db: &Path) -> Option<u64> {
    db.is_file().then_some(0)
}

impl Store {
    fn data_version(&self) -> rusqlite::Result<i64> {
        self.conn.query_row("PRAGMA data_version", [], |r| r.get(0))
    }
}

impl Kept {
    // A failed check counts as a change, so the fresh open that follows reports what is wrong.
    fn current(&self, db: &Path) -> bool {
        file_id(db) == self.file && self.store.data_version().is_ok_and(|v| v == self.version)
    }

    fn patch(&mut self, written: &Written) -> R<()> {
        let (rels, whole) = match written {
            Written::Rows(rows) => (rows, false),
            Written::Subtrees(rels) => (rels, true),
        };
        for rel in rels {
            if rel.is_empty() {
                self.tree = with_root_entries(&self.store, std::mem::take(&mut self.tree))?;
            } else {
                splice(&self.store, &mut self.tree, rel, 0, whole)?;
            }
        }
        Ok(())
    }
}

// The tree at `root`, with the mark of the kept tree it came from; a root no Storage serves is read afresh and has no mark.
pub fn load(root: &Path) -> R<(Mapping, Option<u64>)> {
    let db = db_path(root);
    let mut served = served();
    let Some(slot) = served.get_mut(&db) else {
        drop(served);
        return read(root).map(|tree| (tree, None));
    };
    if let Some(kept) = slot.as_ref().filter(|kept| kept.current(&db)) {
        return Ok((kept.tree.clone(), Some(kept.mark)));
    }
    // Reopened rather than re-read, so the open's version and migration checks run as they would for a fresh load.
    *slot = None;
    let file = file_id(&db);
    let Some(store) = Store::open_existing(root)? else { return Ok((Mapping::new(), None)) };
    // Read before the tree, so a commit landing during the read shows as a change instead of hiding in the kept tree.
    let version = store.data_version().map_err(|e| db_err("read ant.db", &db, &e))?;
    let tree = store.read()?;
    let mark = next_mark();
    *slot = Some(Kept { store, file, version, tree: tree.clone(), mark });
    Ok((tree, Some(mark)))
}

fn read(root: &Path) -> R<Mapping> {
    match Store::open_existing(root)? {
        Some(store) => store.read(),
        None => Ok(Mapping::new()),
    }
}

// False only while the kept tree behind `mark` is still what the db holds.
pub fn changed_since(root: &Path, mark: u64) -> bool {
    let db = db_path(root);
    !served().get(&db).and_then(Option::as_ref).is_some_and(|kept| kept.mark == mark && kept.current(&db))
}

// Through the kept connection the write leaves its version alone, so the kept tree is brought level instead of read again; None means the usual write.
pub fn save(root: &Path, data: &Mapping, touched: &[Vec<String>]) -> Option<R<()>> {
    let db = db_path(root);
    let mut served = served();
    let slot = served.get_mut(&db)?;
    let mut kept = slot.take().filter(|kept| kept.current(&db))?;
    let written = match kept.store.replace_paths(data, touched) {
        Ok(written) => written,
        Err(e) => return Some(Err(e)),
    };
    let small = !matches!(&written, Written::Rows(rows) if rows.len() > PATCH_LIMIT);
    // A failed re-read only costs the kept tree: the write is committed, and the next load reads afresh and reports what is wrong.
    if small && kept.current(&db) && kept.patch(&written).is_ok() {
        kept.mark = next_mark();
        *slot = Some(kept);
    }
    Some(Ok(()))
}

// For writes that leave the tree's rows alone, such as the search index, so they do not cost the next load its kept tree.
pub fn write_beside(root: &Path, write: impl FnOnce(&mut Store) -> R<()>) -> R<()> {
    let db = db_path(root);
    let mut served = served();
    if let Some(slot) = served.get_mut(&db) {
        if let Some(mut kept) = slot.take().filter(|kept| kept.current(&db)) {
            let written = write(&mut kept.store);
            if kept.current(&db) {
                *slot = Some(kept);
            }
            return written;
        }
    }
    drop(served);
    write(&mut Store::open_or_create(root)?)
}

// A read lists the root's own entries ahead of its folders.
fn with_root_entries(store: &Store, tree: Mapping) -> R<Mapping> {
    let mut root = store.read_paths(&[])?;
    root.extend(tree.into_iter().filter(|(key, value)| is_child(key, value)));
    Ok(root)
}

// Ids order siblings, so a held folder keeps its place and a new one, read whole, goes last, as in a full read; a written row re-reads only its own entries.
fn splice(store: &Store, node: &mut Mapping, rel: &[String], at: usize, whole: bool) -> R<()> {
    let name = rel[at].as_str();
    let held = matches!(node.get(name), Some(Value::Mapping(_)));
    if held && at + 1 < rel.len() {
        if let Some(Value::Mapping(child)) = node.get_mut(name) {
            return splice(store, child, rel, at + 1, whole);
        }
    }
    let top = &rel[..=at];
    if held && !whole {
        let Some(own) = store.read_entry(top)? else {
            node.shift_remove(name);
            return Ok(());
        };
        if let Some(Value::Mapping(kept)) = node.get_mut(name) {
            let children: Vec<(Value, Value)> = std::mem::take(kept).into_iter().filter(|(key, value)| is_child(key, value)).collect();
            *kept = own;
            kept.extend(children);
        }
        return Ok(());
    }
    match take_node(store.read_level(top)?, top) {
        Some(entry) => {
            node.insert(Value::String(name.to_string()), Value::Mapping(entry));
        }
        None if held => {
            node.shift_remove(name);
        }
        None => {}
    }
    Ok(())
}

fn take_node(mut tree: Mapping, rel: &[String]) -> Option<Mapping> {
    for part in rel {
        tree = match tree.remove(part.as_str())? {
            Value::Mapping(child) => child,
            _ => return None,
        };
    }
    Some(tree)
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::test_support::{rel, work};

    // Leaves on drop, so the kept connection never outlives the test's folder.
    struct Served<'a>(&'a Path);

    impl<'a> Served<'a> {
        fn new(root: &'a Path) -> Self {
            serve(root);
            Self(root)
        }
    }

    impl Drop for Served<'_> {
        fn drop(&mut self) {
            leave(self.0);
        }
    }

    // Order-sensitive, unlike Mapping's own equality.
    fn text(tree: &Mapping) -> String {
        serde_yaml::to_string(tree).unwrap()
    }

    fn status<'a>(tree: &'a Mapping, name: &str) -> Option<&'a str> {
        tree.get("100.WORK")?.get(name)?.get("status")?.as_str()
    }

    #[test]
    fn a_second_load_hands_back_the_kept_tree() {
        let dir = work("tree-cache-hit");
        assert_eq!(load(dir.path()).unwrap().1, None, "a root no Storage serves keeps nothing");
        let _served = Served::new(dir.path());
        let (first, mark) = load(dir.path()).unwrap();
        let (second, again) = load(dir.path()).unwrap();
        assert!(mark.is_some());
        assert_eq!(again, mark);
        assert_eq!(second, first);
        assert_eq!(text(&second), text(&read(dir.path()).unwrap()));
        assert!(!changed_since(dir.path(), mark.unwrap()));
    }

    #[test]
    fn a_write_from_another_connection_is_read_again() {
        let dir = work("tree-cache-foreign");
        let _served = Served::new(dir.path());
        let (before, mark) = load(dir.path()).unwrap();
        assert_eq!(status(&before, "02.B"), None);
        Connection::open(db_path(dir.path())).unwrap().execute("UPDATE nodes SET status = 'done' WHERE name = '02.B'", []).unwrap();
        assert!(changed_since(dir.path(), mark.unwrap()));
        let (after, again) = load(dir.path()).unwrap();
        assert_ne!(again, mark);
        assert_eq!(status(&after, "02.B"), Some("done"));
    }

    #[test]
    fn a_save_through_the_kept_connection_leaves_the_tree_a_fresh_read_gives() {
        let dir = work("tree-cache-save");
        let _served = Served::new(dir.path());
        let (mut data, _) = load(dir.path()).unwrap();
        let node = data.get_mut("100.WORK").and_then(Value::as_mapping_mut).unwrap();
        node.shift_remove("03.C");
        node.insert("06.New".into(), serde_yaml::from_str("{type: NODE-L2, 01.Deep: {type: NODE-L3}}").unwrap());
        node.get_mut("02.B").and_then(Value::as_mapping_mut).unwrap().insert("status".into(), "done".into());
        data.insert("note".into(), "kept".into());
        save(dir.path(), &data, &[]).expect("written through the kept connection").unwrap();
        assert_eq!(text(&load(dir.path()).unwrap().0), text(&read(dir.path()).unwrap()));

        let keep = data.get_mut("100.WORK").and_then(|n| n.get_mut("01.A")).and_then(Value::as_mapping_mut).unwrap();
        keep.shift_remove("01.Keep");
        keep.insert("02.Added".into(), serde_yaml::from_str("{type: NODE-L3}").unwrap());
        save(dir.path(), &data, &[rel(&["100.WORK", "01.A"]), rel(&["200.New"])]).expect("written through the kept connection").unwrap();
        let (kept, _) = load(dir.path()).unwrap();
        assert_eq!(text(&kept), text(&read(dir.path()).unwrap()));
        assert!(tree_has(&kept, &["100.WORK", "01.A", "02.Added"]) && !tree_has(&kept, &["100.WORK", "01.A", "01.Keep"]));
    }

    fn tree_has(tree: &Mapping, parts: &[&str]) -> bool {
        take_node(tree.clone(), &rel(parts)).is_some()
    }
}
