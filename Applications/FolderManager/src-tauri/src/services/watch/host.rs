// The watches of every storage the host process took over, each on its own thread under its own guard.
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::{guard, log, storage_key, watch};
use crate::domain::error::R;
use crate::services::backup::stamp::local_stamp;
use crate::services::debug_log::{self, sysinfo};

const POLL: Duration = Duration::from_millis(200);

struct Watched {
    root: PathBuf,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<R<()>>,
    _guard: File,
}

pub struct Watchers {
    dir: PathBuf,
    list: Vec<Watched>,
    pub failed: bool,
}

impl Watchers {
    pub fn new(dir: PathBuf) -> Self {
        Watchers { dir, list: Vec::new(), failed: false }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    // A storage being stopped is already gone from the tray while its thread winds down.
    pub fn roots(&self) -> Vec<PathBuf> {
        self.list.iter().filter(|w| !w.stop.load(Ordering::Relaxed)).map(|w| w.root.clone()).collect()
    }

    // Returns true when the list changed, so the tray rebuilds its menu.
    pub fn poll(&mut self) -> bool {
        let mut changed = self.reap();
        for root in guard::drain(&self.dir) {
            changed |= self.add(root);
        }
        changed
    }

    pub fn stop(&self, root: &Path) {
        for w in self.list.iter().filter(|w| w.root == root) {
            log("info", &format!("Watch: stopped from the tray on {}", w.root.display()));
            w.stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn stop_all(&self) {
        self.list.iter().for_each(|w| w.stop.store(true, Ordering::Relaxed));
    }

    pub fn wait(&mut self) {
        while !self.is_empty() {
            self.poll();
            thread::sleep(POLL);
        }
    }

    fn add(&mut self, root: PathBuf) -> bool {
        let Some(root) = crate::infra::scan::find_root(&root) else {
            log("error", &format!("Watch: {} is not an ANT storage", root.display()));
            return false;
        };
        let key = storage_key(&root);
        if self.list.iter().any(|w| storage_key(&w.root) == key) {
            return false;
        }
        let guard = match guard::acquire(&self.dir, &root) {
            Ok(guard) => guard,
            Err(e) => {
                log("error", &format!("Watch: not started on {}: {e}", root.display()));
                self.failed = true;
                return false;
            }
        };
        // In tests the process-wide debug log would catch the lines of every other test.
        if cfg!(not(test)) {
            if let Err(e) = debug_log::start(&local_stamp(), &root, &sysinfo::collect()) {
                eprintln!("Debug log not started: {e}");
            }
        }
        log("info", &format!("Watch: started on {}", root.display()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (root, stop) = (root.clone(), stop.clone());
            thread::spawn(move || {
                let mut on_applied = |r: &super::ApplyReport| {
                    log("info", &format!("Watch: applied {} paths, {} skipped, full sync: {} on {}", r.paths, r.skipped, r.full, root.display()));
                };
                watch(&root, &stop, &mut on_applied)
            })
        };
        self.list.push(Watched { root, stop, thread, _guard: guard });
        true
    }

    fn reap(&mut self) -> bool {
        let (done, running): (Vec<_>, Vec<_>) = std::mem::take(&mut self.list).into_iter().partition(|w| w.thread.is_finished());
        self.list = running;
        let changed = !done.is_empty();
        for Watched { root, thread, .. } in done {
            let failure = match thread.join() {
                Ok(Ok(())) => continue,
                Ok(Err(e)) => e.to_string(),
                Err(_) => "the watcher thread panicked".to_string(),
            };
            log("error", &format!("Watch: stopped on {}: {failure}", root.display()));
            eprintln!("Watch failed on {}: {failure}", root.display());
            self.failed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{work, TempDir};

    #[test]
    fn storages_join_once_and_stopping_one_keeps_the_others() {
        let guards = TempDir::new("watch-host-list");
        let (a, b) = (work("watch-host-a"), work("watch-host-b"));
        let mut watchers = Watchers::new(guards.path().to_path_buf());
        guard::enqueue(guards.path(), a.path()).unwrap();
        assert!(watchers.poll());
        guard::enqueue(guards.path(), a.path()).unwrap();
        guard::enqueue(guards.path(), b.path()).unwrap();
        assert!(watchers.poll());
        assert_eq!(watchers.roots().len(), 2);
        assert!(guard::acquire(guards.path(), a.path()).is_err());
        let first = watchers.roots()[0].clone();
        watchers.stop(&first);
        assert_eq!(watchers.roots().len(), 1);
        while watchers.list.len() > 1 {
            watchers.poll();
            thread::sleep(POLL);
        }
        assert!(!watchers.is_empty() && !watchers.failed);
        watchers.stop_all();
        watchers.wait();
        assert!(watchers.roots().is_empty() && !watchers.failed);
        drop(guard::acquire(guards.path(), a.path()).unwrap());
    }

    #[test]
    fn a_request_for_a_folder_that_is_no_storage_is_dropped() {
        let guards = TempDir::new("watch-host-bad");
        let mut watchers = Watchers::new(guards.path().to_path_buf());
        guard::enqueue(guards.path(), &guards.path().join("Gone")).unwrap();
        assert!(!watchers.poll() && watchers.is_empty());
    }
}
