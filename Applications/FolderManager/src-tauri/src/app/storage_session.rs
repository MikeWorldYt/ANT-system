// The storage the app has open: its root, the start path it was found from, the in-process lock and the read connections that serve searches and listings.
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, RwLock};

use serde::Serialize;

use crate::domain::config::{DEPTH_CEILING, MAX_DEPTH};
use crate::domain::error::{FmError, R};
use crate::infra::storage::db::{tree_cache, Store};
use crate::services::debug_log;
use crate::services::index::{file_index, search_index};
use crate::services::tree::depth;
use crate::services::tree::tree_node::TreeNode;
use crate::services::updater;

pub struct Storage {
    pub start: RwLock<PathBuf>,
    pub root: RwLock<Option<PathBuf>>,
    pub lock: Mutex<()>,
    // Idle connections of one root; each read takes its own, so a search never waits for another search or a listing.
    pub(crate) readers: Mutex<Option<(PathBuf, Vec<Store>)>>,
    // Shared by every read and taken whole by close_reader, so it returns only once no read handle is open.
    reading: RwLock<()>,
    // The first load's tree, whose search index is written after the window paints.
    index_due: Mutex<Option<(PathBuf, Vec<TreeNode>)>>,
}

impl Storage {
    pub fn resolve(start: PathBuf) -> Self {
        let root = crate::infra::scan::find_root(&start);
        if let Some(root) = &root {
            tree_cache::serve(root);
        }
        Self { start: RwLock::new(start), root: RwLock::new(root), lock: Mutex::new(()), readers: Mutex::new(None), reading: RwLock::new(()), index_due: Mutex::new(None) }
    }

    pub(crate) fn defer_index(&self, root: &Path, nodes: Vec<TreeNode>) {
        *self.index_due.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some((root.to_path_buf(), nodes));
    }

    // The mutex is held while the index is written, so a search or an edit that comes meanwhile waits for it instead of reading the old one.
    pub(crate) fn settle_index(&self) -> R<()> {
        let mut due = self.index_due.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match due.take() {
            Some((root, nodes)) => search_index::rebuild_from_nodes(&root, &nodes),
            None => Ok(()),
        }
    }

    // Nothing waits on the answer here, so a failed write goes to the debug log; the next manual refresh rebuilds the index.
    pub(crate) fn settle_index_or_log(&self) {
        if let Err(e) = self.settle_index() {
            if let Err(log) = debug_log::line("error", &format!("Could not write the search index: {e}")) {
                eprintln!("{log}");
            }
        }
    }

    pub fn root(&self) -> R<PathBuf> {
        read(&self.root).ok_or_else(|| FmError::StorageNotFound { start: self.start().display().to_string() })
    }

    pub fn start(&self) -> PathBuf {
        read(&self.start)
    }

    pub fn set_start(&self, start: PathBuf) {
        write(&self.start, start);
    }

    pub fn reset(&self, start: PathBuf) {
        self.close_reader();
        self.serve(crate::infra::scan::find_root(&start));
        self.set_start(start);
    }

    pub fn set_root(&self, root: PathBuf) {
        self.close_reader();
        self.serve(Some(root));
    }

    // Loads of the open root keep their parsed tree between calls; the root left behind is read afresh again.
    fn serve(&self, root: Option<PathBuf>) {
        if let Some(old) = read(&self.root) {
            tree_cache::leave(&old);
        }
        if let Some(new) = &root {
            tree_cache::serve(new);
        }
        write(&self.root, root);
    }

    // Searches read the index fields, so a deferred index write lands before them.
    pub fn with_reader<T: Default>(&self, f: impl FnOnce(&Store) -> R<T>) -> R<T> {
        self.settle_index()?;
        self.read_store(&self.root()?, f)
    }

    // Runs a read on a kept connection, so the open's PRAGMAs and schema checks run once per connection, not once per read.
    // A missing db answers empty and stays missing: only the load after the health check may create it.
    pub fn read_store<T: Default>(&self, root: &Path, f: impl FnOnce(&Store) -> R<T>) -> R<T> {
        let _reading = self.reading.read().unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(store) = self.take_idle(root).map_or_else(|| Store::open_existing(root), |store| Ok(Some(store)))? else { return Ok(T::default()) };
        let answer = f(&store);
        self.keep_idle(root, store);
        answer
    }

    fn take_idle(&self, root: &Path) -> Option<Store> {
        let mut slot = self.readers.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match slot.as_mut() {
            Some((open_root, idle)) if *open_root == *root => idle.pop(),
            _ => {
                *slot = Some((root.to_path_buf(), Vec::new()));
                None
            }
        }
    }

    // A connection to a root the storage has left since it was taken is dropped, not kept.
    fn keep_idle(&self, root: &Path, store: Store) {
        let mut slot = self.readers.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((_, idle)) = slot.as_mut().filter(|(open_root, _)| *open_root == *root) {
            idle.push(store);
        }
    }

    // An open handle would block a rename or a restore of the files it reads, so those close them first, after the reads in flight end.
    pub fn close_reader(&self) {
        let _no_reads = self.reading.write().unwrap_or_else(|poisoned| poisoned.into_inner());
        *self.readers.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        if let Some(root) = read(&self.root) {
            tree_cache::close(&root);
            file_index::forget(&root);
        }
    }

    // Edits patch the search index in place, so a deferred full write must land before them.
    pub fn guard(&self) -> MutexGuard<'_, ()> {
        let guard = self.lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.settle_index_or_log();
        guard
    }
}

// The kept tree holds ant.db open, so it goes with the Storage that served it.
impl Drop for Storage {
    fn drop(&mut self) {
        if let Some(root) = read(&self.root) {
            tree_cache::leave(&root);
        }
    }
}

// A panic while a path was held leaves it intact, so the lock is used as is.
fn read<T: Clone>(lock: &RwLock<T>) -> T {
    lock.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

fn write<T>(lock: &RwLock<T>, value: T) {
    *lock.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = value;
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageInfo {
    pub root: String,
    pub app_version: String,
    pub max_depth: usize,
    pub depth_options: Vec<usize>,
    pub depth_warning: Option<String>,
}

impl StorageInfo {
    pub fn of(root: &Path) -> R<Self> {
        let setting = depth::read(root)?;
        Ok(Self {
            root: root.to_string_lossy().into_owned(),
            app_version: updater::CURRENT_VERSION.to_string(),
            max_depth: setting.limit,
            depth_options: (MAX_DEPTH..=DEPTH_CEILING).collect(),
            depth_warning: setting.warning,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::infra::storage::db::db_path;
    use crate::services::tree::tree_store;
    use crate::test_support::{remove_db, work};

    #[test]
    fn a_read_without_a_db_answers_empty_and_does_not_create_it() {
        let dir = work("reader-no-db");
        remove_db(dir.path());
        let storage = Storage::resolve(dir.path().to_path_buf());
        assert_eq!(storage.with_reader(Store::favorites).unwrap(), Vec::<Vec<String>>::new());
        assert!(!db_path(dir.path()).exists());
    }

    #[test]
    fn a_read_opens_the_db_once_it_exists() {
        let dir = work("reader-db");
        let storage = Storage::resolve(dir.path().to_path_buf());
        assert_eq!(storage.with_reader(Store::favorites).unwrap(), Vec::<Vec<String>>::new());
        assert!(storage.readers.lock().unwrap().is_some());
    }

    #[test]
    fn closing_the_readers_lets_go_of_the_kept_tree() {
        let dir = work("reader-kept-tree");
        let storage = Storage::resolve(dir.path().to_path_buf());
        assert!(!tree_store::load(dir.path()).unwrap().is_empty());
        storage.close_reader();
        remove_db(dir.path());
        assert!(tree_store::load(dir.path()).unwrap().is_empty());
        assert!(!db_path(dir.path()).exists());
    }

    fn idle(storage: &Storage) -> Option<usize> {
        storage.readers.lock().unwrap().as_ref().map(|(_, idle)| idle.len())
    }

    #[test]
    fn reads_one_after_another_reuse_one_connection() {
        let dir = work("reader-reuse");
        let storage = Storage::resolve(dir.path().to_path_buf());
        for _ in 0..3 {
            storage.read_store(dir.path(), |store| store.read_level(&[])).unwrap();
        }
        assert_eq!(idle(&storage), Some(1));
        storage.close_reader();
        assert_eq!(idle(&storage), None);
    }

    #[test]
    fn a_read_does_not_wait_for_another_in_flight() {
        let dir = work("reader-parallel");
        let storage = &Storage::resolve(dir.path().to_path_buf());
        let (entered, on_entered) = mpsc::channel();
        let (finished, on_finished) = mpsc::channel();
        std::thread::scope(|s| {
            let slow = s.spawn(move || {
                storage.with_reader(|store| {
                    entered.send(()).unwrap();
                    let overlapped = on_finished.recv_timeout(Duration::from_secs(5)).is_ok();
                    store.favorites().map(|_| overlapped)
                })
            });
            on_entered.recv().unwrap();
            storage.with_reader(Store::favorites).unwrap();
            finished.send(()).unwrap();
            assert!(slow.join().unwrap().unwrap(), "the second read waited for the first");
        });
        assert_eq!(idle(storage), Some(2));
    }
}
