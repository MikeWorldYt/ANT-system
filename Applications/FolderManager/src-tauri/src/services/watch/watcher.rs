// Recursive notify watcher that gathers events into batches separated by a quiet period.
use crate::services::automations::dictionary::DICTIONARY_FILE;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use notify::event::ModifyKind;
use notify::{Event, EventKind, RecursiveMode, Watcher};

use super::filter::relative;
use super::{apply, apply_batch, log, ApplyReport};
use crate::domain::error::{FmError, R};
use crate::services::index::file_index;

const QUIET: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(200);
// Some platforms never report their own root being renamed away, so a slow check backs the events up.
const ROOT_CHECK: Duration = Duration::from_secs(3);
// Past this many paths the batch is a full sync anyway, so more paths would only cost memory.
const MAX_PENDING: usize = 10_000;

#[derive(Default)]
struct Batch {
    paths: BTreeSet<PathBuf>,
    rescan: Option<String>,
    last: Option<Instant>,
}

impl Batch {
    fn add(&mut self, event: notify::Result<Event>) {
        match event {
            Ok(event) if matches!(event.kind, EventKind::Access(_)) => return,
            Ok(event) => {
                if event.need_rescan() {
                    self.rescan.get_or_insert_with(|| "the watcher asked for a rescan".to_string());
                }
                for path in event.paths {
                    if self.paths.len() < MAX_PENDING {
                        self.paths.insert(path);
                    } else {
                        self.rescan.get_or_insert_with(|| format!("more than {MAX_PENDING} changed paths"));
                    }
                }
            }
            Err(e) => {
                self.rescan.get_or_insert_with(|| format!("watcher error: {e}"));
            }
        }
        self.last = Some(Instant::now());
    }

    fn settled(&self) -> bool {
        self.last.is_some_and(|t| t.elapsed() >= QUIET)
    }
}

// An error also counts, since a watched folder that vanished often reports itself that way.
fn root_event(event: &notify::Result<Event>, root: &Path) -> bool {
    match event {
        Ok(e) => matches!(e.kind, EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))) && e.paths.iter().any(|p| p == root),
        Err(_) => true,
    }
}

pub fn watch(root: &Path, stop: &AtomicBool, on_applied: &mut dyn FnMut(&ApplyReport)) -> R<()> {
    let (tx, rx) = mpsc::channel();
    let start_err = |e: notify::Error| FmError::Internal { message: format!("Could not watch {}: {e}", root.display()) };
    let mut watcher = notify::recommended_watcher(tx).map_err(start_err)?;
    watcher.watch(root, RecursiveMode::Recursive).map_err(start_err)?;
    let mut batch = Batch::default();
    let (mut suspect, mut next_check) = (false, Instant::now() + ROOT_CHECK);
    while !stop.load(Ordering::Relaxed) {
        match rx.recv_timeout(POLL) {
            Ok(event) => {
                suspect |= root_event(&event, root);
                batch.add(event);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(FmError::Internal { message: format!("The watcher of {} stopped", root.display()) });
            }
        }
        if suspect || Instant::now() >= next_check {
            if !root.is_dir() {
                log("info", &format!("Watch: {} was renamed, moved or deleted, so its watcher ended", root.display()));
                return Ok(());
            }
            (suspect, next_check) = (false, Instant::now() + ROOT_CHECK);
        }
        if let Err(e) = file_index::tick(root) {
            log("error", &format!("Watch: the files table could not be rebuilt: {e}"));
        }
        if batch.settled() {
            let done = std::mem::take(&mut batch);
            let paths: Vec<PathBuf> = done.paths.into_iter().collect();
            let rels: Vec<Vec<String>> = paths.iter().filter_map(|p| relative(root, p)).collect();
            if let Err(e) = file_index::follow(root, &rels, done.rescan.is_some()) {
                log("error", &format!("Watch: the files table will be rebuilt: {e}"));
            }
            let applied = match &done.rescan {
                Some(reason) => apply::apply(root, &paths, Some(reason)),
                None => apply_batch(root, &paths),
            };
            match applied {
                Ok(mut report) => {
                    report.dictionary = paths.iter().any(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(DICTIONARY_FILE)));
                    on_applied(&report);
                    super::auto_run::run(root, &paths);
                }
                Err(e) => log("error", &format!("Watch: batch of {} paths not applied: {e}", paths.len())),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{rel, work, yaml};
    use crate::services::tree::tree_store;

    #[test]
    fn an_error_or_too_many_paths_turn_the_batch_into_a_rescan() {
        let mut batch = Batch::default();
        batch.add(Ok(Event::new(EventKind::Any).add_path(PathBuf::from("a"))));
        assert!(batch.rescan.is_none() && !batch.settled());
        batch.add(Err(notify::Error::generic("boom")));
        assert!(batch.rescan.as_deref().is_some_and(|r| r.contains("boom")));
        let mut full = Batch::default();
        let many = (0..=MAX_PENDING).fold(Event::new(EventKind::Any), |e, n| e.add_path(PathBuf::from(n.to_string())));
        full.add(Ok(many));
        assert_eq!(full.paths.len(), MAX_PENDING);
        assert!(full.rescan.is_some());
    }

    #[test]
    fn only_the_root_leaving_or_an_error_makes_the_watcher_check_it() {
        let root = Path::new("Store");
        let event = |kind, path: &str| Ok(Event::new(kind).add_path(PathBuf::from(path)));
        assert!(root_event(&event(EventKind::Remove(notify::event::RemoveKind::Folder), "Store"), root));
        assert!(root_event(&event(EventKind::Modify(ModifyKind::Name(notify::event::RenameMode::From)), "Store"), root));
        assert!(root_event(&Err(notify::Error::generic("gone")), root));
        assert!(!root_event(&event(EventKind::Remove(notify::event::RemoveKind::Folder), "Store/100.WORK"), root));
        assert!(!root_event(&event(EventKind::Create(notify::event::CreateKind::Folder), "Store"), root));
    }

    #[test]
    fn a_folder_made_while_watching_is_applied_then_the_watch_stops() {
        let dir = work("watch-live");
        let root = dir.path().to_path_buf();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let flag = stop.clone();
        let handle = std::thread::spawn(move || watch(&root, &flag, &mut |r| tx.send(r.clone()).unwrap()));
        std::thread::sleep(Duration::from_millis(500));
        dir.mkdir("100.WORK/06.New");
        let report = rx.recv_timeout(Duration::from_secs(20)).unwrap();
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap().unwrap();
        assert!(report.paths >= 1, "{report:?}");
        assert_eq!(tree_store::get_type(&yaml(dir.path()), &rel(&["100.WORK", "06.New"])), "NODE-L2");
    }

    // notify opens the root with FILE_SHARE_DELETE, so the storage can still be renamed while it is watched.
    #[cfg(windows)]
    #[test]
    fn the_watched_storage_can_be_renamed_and_the_watch_still_stops() {
        let parent = crate::test_support::TempDir::new("watch-rename");
        parent.mkdir("Store/999.Settings/00.Core");
        parent.mkdir("Store/100.WORK");
        let (root, renamed) = (parent.path().join("Store"), parent.path().join("Renamed"));
        tree_store::save(&root, &serde_yaml::from_str("100.WORK: {type: NODE-L1}").unwrap()).unwrap();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let (flag, watched) = (stop.clone(), root.clone());
        let handle = std::thread::spawn(move || watch(&watched, &flag, &mut |_| {}));
        std::thread::sleep(Duration::from_millis(500));
        std::fs::rename(&root, &renamed).unwrap();
        std::thread::sleep(QUIET + Duration::from_millis(500));
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap().unwrap();
        assert!(!root.exists());
        assert!(renamed.join(".ant/ant.db").is_file());
    }

    #[test]
    fn a_watch_ends_by_itself_once_its_root_is_renamed_away() {
        let parent = crate::test_support::TempDir::new("watch-gone-root");
        parent.mkdir("Store/100.WORK");
        let (root, renamed) = (parent.path().join("Store"), parent.path().join("Renamed"));
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let (flag, watched) = (stop.clone(), root.clone());
        let (done, ended) = mpsc::channel();
        std::thread::spawn(move || done.send(watch(&watched, &flag, &mut |_| {})));
        std::thread::sleep(Duration::from_millis(500));
        std::fs::rename(&root, &renamed).unwrap();
        let result = ended.recv_timeout(ROOT_CHECK * 3);
        stop.store(true, Ordering::Relaxed);
        assert!(result.expect("the watch kept running").is_ok());
    }
}
