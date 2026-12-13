// Live progress of every copy, move and deletion the window shows: copies run in chunks so they can report, pause and be cancelled, each on its own.
use std::cell::Cell;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};

const CHUNK: usize = 1 << 20;
const PAUSE_POLL: Duration = Duration::from_millis(100);

#[derive(Clone, Serialize, Deserialize, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub id: u64,
    pub action: String,
    pub from: String,
    pub to: String,
    pub bytes_total: u64,
    pub bytes_done: u64,
    pub files_total: u64,
    pub files_done: u64,
    pub current: String,
    pub paused: bool,
    pub finished: bool,
    // Sources the job left where they were; an MCP process of an older build does not send it.
    #[serde(default)]
    pub failed: u64,
}

struct Entry {
    progress: Progress,
    cancelled: bool,
    // A deletion reports one call per item from other threads, so it takes the items no thread-bound job claims.
    ambient: bool,
}

static JOBS: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static BOUND: Cell<Option<u64>> = const { Cell::new(None) };
}

fn jobs() -> MutexGuard<'static, Vec<Entry>> {
    JOBS.lock().unwrap_or_else(|e| e.into_inner())
}

// A thread bound to a job that ended falls through, since pooled threads outlive the jobs they served.
fn current(jobs: &[Entry]) -> Option<usize> {
    BOUND.with(Cell::get).and_then(|id| jobs.iter().position(|e| e.progress.id == id)).or_else(|| jobs.iter().rposition(|e| e.ambient))
}

fn current_id() -> Option<u64> {
    let jobs = jobs();
    current(&jobs).map(|i| jobs[i].progress.id)
}

fn with(f: impl FnOnce(&mut Progress)) {
    let mut jobs = jobs();
    if let Some(i) = current(&jobs) {
        f(&mut jobs[i].progress);
    }
}

fn with_id(id: u64, f: impl FnOnce(&mut Entry)) {
    if let Some(entry) = jobs().iter_mut().find(|e| e.progress.id == id) {
        f(entry);
    }
}

pub fn snapshot(id: u64) -> Option<Progress> {
    jobs().iter().find(|e| e.progress.id == id).map(|e| e.progress.clone())
}

pub fn running() -> bool {
    !jobs().is_empty()
}

// An agent's job runs in another process, so the window's job takes its numbers from the ticks it receives.
pub fn mirror(id: u64, progress: Progress) {
    with_id(id, |e| e.progress = Progress { id, paused: e.progress.paused, ..progress });
}

// What the user pressed on the job's card: paused, cancelled.
pub fn flags(id: u64) -> (bool, bool) {
    jobs().iter().find(|e| e.progress.id == id).map_or((false, false), |e| (e.progress.paused, e.cancelled))
}

pub fn cancel(id: u64) {
    with_id(id, |e| e.cancelled = true);
}

pub fn set_paused(id: u64, on: bool) {
    with_id(id, |e| e.progress.paused = on);
}

// Links are not followed, as the copies themselves skip or refuse them.
fn measure(path: &Path, bytes: &mut u64, files: &mut u64) {
    let Ok(meta) = fs::symlink_metadata(path) else { return };
    if meta.is_file() {
        *bytes += meta.len();
        *files += 1;
    } else if meta.is_dir() && !meta.file_type().is_symlink() {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            measure(&entry.path(), bytes, files);
        }
    }
}

pub struct Job(u64);

impl Job {
    pub fn id(&self) -> u64 {
        self.0
    }

    // The thread that does the work binds the job, so its copies and items count here and nowhere else.
    pub fn bind(self) -> Self {
        BOUND.with(|b| b.set(Some(self.0)));
        self
    }

    pub fn ambient(self) -> Self {
        with_id(self.0, |e| e.ambient = true);
        self
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        jobs().retain(|e| e.progress.id != self.0);
        BOUND.with(|b| {
            if b.get() == Some(self.0) {
                b.set(None);
            }
        });
    }
}

pub fn size_of(path: &Path) -> u64 {
    let (mut bytes, mut files) = (0, 0);
    measure(path, &mut bytes, &mut files);
    bytes
}

// A moved source is gone from its place, so one still there was refused; a copy that counted no file placed nothing.
pub fn settle(p: &mut Progress, sources: &[PathBuf]) {
    if p.action == "Moving" {
        let (mut bytes, mut files) = (0, 0);
        for s in sources.iter().filter(|s| fs::symlink_metadata(s).is_ok()) {
            p.failed += 1;
            measure(s, &mut bytes, &mut files);
        }
        // A move within one drive renames instead of copying, so what left its place is what was done.
        if p.failed > 0 || (p.bytes_done == 0 && p.files_done == 0) {
            (p.bytes_done, p.files_done) = (p.bytes_total.saturating_sub(bytes), p.files_total.saturating_sub(files));
        }
    } else if p.action == "Copying" && p.files_total > 0 && p.files_done == 0 {
        p.failed = sources.len() as u64;
    } else if p.bytes_done == 0 && p.files_done == 0 {
        (p.bytes_done, p.files_done) = (p.bytes_total, p.files_total);
    }
    p.finished = true;
}

// A copy or move counts every file it carries; a deletion counts the items it was given, since each goes to the bin whole.
pub fn begin_as(action: &str, sources: &[PathBuf], to: &str, per_item: bool) -> Job {
    let (mut bytes_total, mut files_total) = (0, 0);
    for s in sources {
        measure(s, &mut bytes_total, &mut files_total);
    }
    if per_item {
        files_total = sources.len() as u64;
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed) + 1;
    let from = sources.first().and_then(|p| p.parent()).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let progress = Progress { id, action: action.to_string(), from, to: to.to_string(), bytes_total, files_total, ..Progress::default() };
    jobs().push(Entry { progress, cancelled: false, ambient: false });
    Job(id)
}

pub fn place_name(root: &Path, target: &[String]) -> String {
    target.last().cloned().unwrap_or_else(|| root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
}

pub fn item_done(name: &str, bytes: u64) {
    with(|j| {
        j.current = name.to_string();
        j.bytes_done += bytes;
        j.files_done += 1;
    });
}

// Called between items, so a paused deletion waits there and a cancelled one stops before the next item.
pub fn checkpoint() -> io::Result<()> {
    wait_or_cancel()
}

fn wait_or_cancel() -> io::Result<()> {
    let Some(id) = current_id() else { return Ok(()) };
    loop {
        let (paused, cancelled) = flags(id);
        if cancelled {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled by the user"));
        }
        if !paused {
            return Ok(());
        }
        std::thread::sleep(PAUSE_POLL);
    }
}

// Like fs::copy, it keeps the modified time, so the copy reads as the same file; the caller removes a partial copy on error.
pub fn copy(from: &Path, to: &Path) -> io::Result<u64> {
    with(|j| j.current = from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let mut src = File::open(from)?;
    let meta = src.metadata()?;
    let mut dst = fs::OpenOptions::new().write(true).create(true).truncate(true).open(to)?;
    let mut buf = vec![0; CHUNK];
    let mut total = 0;
    loop {
        wait_or_cancel()?;
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n])?;
        total += n as u64;
        with(|j| j.bytes_done += n as u64);
    }
    dst.set_permissions(meta.permissions())?;
    dst.set_modified(meta.modified()?)?;
    with(|j| j.files_done += 1);
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn copies_report_bytes_and_files_and_keep_the_modified_time() {
        let dir = TempDir::new("transfer");
        let a = dir.path().join("a.bin");
        fs::write(&a, vec![7u8; 3000]).unwrap();
        let job = begin_as("Copying", &[a.clone()], "Dest", false).bind();
        assert_eq!(snapshot(job.id()).map(|p| (p.bytes_total, p.files_total)), Some((3000, 1)));
        copy(&a, &dir.path().join("b.bin")).unwrap();
        let p = snapshot(job.id()).unwrap();
        assert_eq!((p.bytes_done, p.files_done), (3000, 1), "{p:?}");
        assert_eq!(fs::metadata(&a).unwrap().modified().unwrap(), fs::metadata(dir.path().join("b.bin")).unwrap().modified().unwrap());
    }

    #[test]
    fn concurrent_jobs_keep_their_own_numbers() {
        let first = begin_as("Moving", &[], "A", false).bind();
        let second = begin_as("Copying", &[], "B", false);
        item_done("one", 10);
        assert_eq!(snapshot(first.id()).map(|p| (p.bytes_done, p.files_done)), Some((10, 1)));
        assert_eq!(snapshot(second.id()).map(|p| (p.bytes_done, p.files_done)), Some((0, 0)));
        assert_ne!(first.id(), second.id());
    }

    #[test]
    fn cancel_and_pause_reach_only_the_job_they_name() {
        let first = begin_as("Moving", &[], "A", false).bind();
        let second = begin_as("Copying", &[], "B", false);
        set_paused(second.id(), true);
        cancel(second.id());
        assert_eq!((flags(first.id()), flags(second.id())), ((false, false), (true, true)));
        assert_eq!(snapshot(second.id()).map(|p| p.paused), Some(true));
        assert!(checkpoint().is_ok());
        cancel(first.id());
        assert!(checkpoint().is_err());
    }

    #[test]
    fn a_job_that_ends_leaves_the_registry() {
        let job = begin_as("Moving", &[], "A", false).bind();
        let id = job.id();
        drop(job);
        assert_eq!(snapshot(id), None);
        assert!(checkpoint().is_ok());
    }

    #[test]
    fn items_from_unbound_threads_reach_the_deletion_the_window_opened() {
        let job = begin_as("Deleting", &[], "Recycle Bin", true).ambient();
        let id = job.id();
        std::thread::spawn(|| item_done("x", 5)).join().unwrap();
        assert_eq!(snapshot(id).map(|p| (p.bytes_done, p.files_done)), Some((5, 1)));
    }

    #[test]
    fn a_mirrored_tick_keeps_the_card_id_and_the_users_pause() {
        let job = begin_as("Moving", &[], "A", false);
        set_paused(job.id(), true);
        mirror(job.id(), Progress { id: 99, bytes_done: 4, ..Progress::default() });
        let p = snapshot(job.id()).unwrap();
        assert_eq!((p.id, p.bytes_done, p.paused), (job.id(), 4, true));
    }
}
