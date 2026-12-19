// Keeps the files table of a watched storage level with its folders, so a file search reads it instead of walking the disk.
// Only a watcher in this process vouches for the table: one it has not rebuilt, or that no one here watches, is never read.
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use super::disk_search::list_files;
use crate::domain::config::is_hidden_dir;
use crate::domain::error::R;
use crate::infra::scan::{visible_folders, ListingScope};
use crate::infra::storage::db::{db_path, folder_key, tree_cache, FilesChange, Store};

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Stale,
    Building,
    Fresh,
    Failed,
}

static STATES: LazyLock<Mutex<HashMap<PathBuf, State>>> = LazyLock::new(Default::default);

fn states() -> MutexGuard<'static, HashMap<PathBuf, State>> {
    STATES.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Watched(PathBuf);

// Starts stale, so whatever an earlier session or another process left in the table is rebuilt before it is trusted.
pub fn watched(root: &Path) -> Watched {
    let db = db_path(root);
    states().insert(db.clone(), State::Stale);
    Watched(db)
}

impl Drop for Watched {
    fn drop(&mut self) {
        states().remove(&self.0);
    }
}

pub fn ready(root: &Path) -> bool {
    states().get(&db_path(root)) == Some(&State::Fresh)
}

// A db closed for a restore or a rename may come back holding another table, so it is rebuilt.
pub fn forget(root: &Path) {
    if let Some(state) = states().get_mut(&db_path(root)) {
        *state = State::Stale;
    }
}

// Runs on the watcher's thread after its watch started, so every change after the walk reaches the table as an event.
pub fn tick(root: &Path) -> R<()> {
    let db = db_path(root);
    match states().get_mut(&db) {
        // Only the window's load creates ant.db, so a storage without one waits for it.
        Some(state) if *state == State::Stale && db.is_file() => *state = State::Building,
        _ => return Ok(()),
    }
    let built = rebuild(root);
    // A forget during the walk left it stale, so the next tick walks again.
    if let Some(state) = states().get_mut(&db).filter(|state| **state == State::Building) {
        *state = if built.is_ok() { State::Fresh } else { State::Failed };
    }
    built
}

fn rebuild(root: &Path) -> R<()> {
    let mut rows = Vec::new();
    for name in visible_folders(root)? {
        add_folder(&root.join(&name), &mut vec![name], &mut rows)?;
    }
    tree_cache::write_beside(root, |store| store.replace_files(&rows))
}

// The folder's own row and files, then the same for every visible folder under it, as the disk walk lists them.
fn add_folder(dir: &Path, parts: &mut Vec<String>, rows: &mut Vec<(String, String)>) -> R<()> {
    let key = folder_key(parts);
    rows.push((key.clone(), String::new()));
    rows.extend(list_files(dir)?.into_iter().map(|name| (key.clone(), name)));
    for name in visible_folders(dir)? {
        let child = dir.join(&name);
        parts.push(name);
        add_folder(&child, parts, rows)?;
        parts.pop();
    }
    Ok(())
}

// Re-reads the folders the changed paths sit in; a failed update leaves the table stale, so it is rebuilt rather than trusted.
pub fn follow(root: &Path, rels: &[Vec<String>], rescan: bool) -> R<()> {
    let db = db_path(root);
    let dirs: BTreeSet<Vec<String>> =
        rels.iter().filter(|rel| !rel.iter().any(|part| is_hidden_dir(part))).map(|rel| rel[..rel.len().saturating_sub(1)].to_vec()).collect();
    match states().get_mut(&db) {
        Some(state) if rescan || (*state == State::Failed && !dirs.is_empty()) => {
            *state = State::Stale;
            return Ok(());
        }
        Some(State::Fresh) if !dirs.is_empty() && db.is_file() => {}
        _ => return Ok(()),
    }
    let _scope = ListingScope::open();
    // The disk walk runs on its own connection, so the kept one is held only for the short write.
    let updated = Store::open_existing(root).and_then(|store| match store {
        Some(store) => {
            let change = plan(root, &store, &dirs)?;
            drop(store);
            if change.is_empty() { Ok(()) } else { tree_cache::write_beside(root, |kept| kept.change_files(&change)) }
        }
        None => Ok(()),
    });
    if updated.is_err() {
        forget(root);
    }
    updated
}

// Parents come before their children in `dirs`, so a folder walked whole here is not read again for a change inside it.
fn plan(root: &Path, store: &Store, dirs: &BTreeSet<Vec<String>>) -> R<FilesChange> {
    let mut change = FilesChange::default();
    let (mut walked, mut read) = (Vec::<Vec<String>>::new(), BTreeSet::new());
    for dir in dirs {
        if !visible(root, dir)? {
            let key = folder_key(dir);
            if !dir.is_empty() && store.holds_folder(&key)? {
                change.dropped.push(key);
            }
            continue;
        }
        // A folder the table does not know yet comes in whole from the nearest one it does.
        let mut rel = dir.clone();
        while !rel.is_empty() && !store.folder_files(&folder_key(&rel))?.0 {
            rel.pop();
        }
        if walked.iter().any(|w| rel.starts_with(w)) || !read.insert(rel.clone()) {
            continue;
        }
        relist(root, store, &rel, &mut change, &mut walked)?;
    }
    Ok(change)
}

// Compares one known folder with the disk: its own files, the folders gone from it and the new ones, which are walked whole.
fn relist(root: &Path, store: &Store, rel: &[String], change: &mut FilesChange, walked: &mut Vec<Vec<String>>) -> R<()> {
    let dir = rel.iter().fold(root.to_path_buf(), |dir, part| dir.join(part));
    let key = folder_key(rel);
    // The walk never lists the storage root's own files.
    if !rel.is_empty() {
        let listed = list_files(&dir)?;
        if store.folder_files(&key)?.1 != listed {
            change.listed.push(key.clone());
            change.rows.extend(listed.into_iter().map(|name| (key.clone(), name)));
        }
    }
    let known = store.child_folders(&key)?;
    let visible = visible_folders(&dir)?;
    let mut parts = rel.to_vec();
    for name in known.iter().filter(|name| !visible.contains(name)) {
        parts.push(name.clone());
        change.dropped.push(folder_key(&parts));
        parts.pop();
    }
    for name in visible.into_iter().filter(|name| !known.contains(name)) {
        let child = dir.join(&name);
        parts.push(name);
        add_folder(&child, &mut parts, &mut change.rows)?;
        walked.push(parts.clone());
        parts.pop();
    }
    Ok(())
}

// Whether the disk walk reaches `rel`: each step down must be a visible folder of the one above.
fn visible(root: &Path, rel: &[String]) -> R<bool> {
    let mut dir = root.to_path_buf();
    for name in rel {
        if !dir.is_dir() || !visible_folders(&dir)?.contains(name) {
            return Ok(false);
        }
        dir.push(name);
    }
    Ok(dir.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::work;

    #[test]
    fn a_rescan_or_a_forget_leaves_the_table_stale_until_the_next_tick() {
        let dir = work("files-stale");
        let _watched = watched(dir.path());
        assert!(!ready(dir.path()), "a new watch trusts no table before rebuilding it");
        tick(dir.path()).unwrap();
        assert!(ready(dir.path()));
        follow(dir.path(), &[], true).unwrap();
        assert!(!ready(dir.path()));
        tick(dir.path()).unwrap();
        forget(dir.path());
        assert!(!ready(dir.path()));
        tick(dir.path()).unwrap();
        assert!(ready(dir.path()));
    }
}
