// Totals a folder's file sizes for the Details view, which shows them without waiting on the walk.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use crate::infra::fs_safe::is_link;

const WORKERS: usize = 4;
// Only the newest request keeps walking; no total is cached because a directory's mtime ignores in-place edits and deep changes.
static LATEST: AtomicU64 = AtomicU64::new(0);

// Called as a request arrives, before it is queued, so older walks stop at their next folder.
pub fn supersede() -> u64 {
    LATEST.fetch_add(1, Ordering::SeqCst) + 1
}

// Links and junctions lead elsewhere and unreadable entries are left out, so the sum is what the folder itself holds; None when cancelled.
fn walk(dir: &Path, cancelled: &impl Fn() -> bool) -> Option<u64> {
    let mut sum = 0;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        if cancelled() {
            return None;
        }
        let Ok(entries) = std::fs::read_dir(&next) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if is_link(&meta) {
                continue;
            }
            if meta.is_dir() {
                pending.push(entry.path());
            } else {
                sum += meta.len();
            }
        }
    }
    Some(sum)
}

// Walks the folders on a few threads and reports each total as it is done; a folder is skipped once a newer request exists.
pub fn run<K: Sync>(jobs: &[(K, PathBuf)], ticket: u64, report: impl Fn(&K, u64) + Sync) {
    let next = AtomicUsize::new(0);
    let live = || LATEST.load(Ordering::SeqCst) == ticket;
    std::thread::scope(|scope| {
        for _ in 0..WORKERS.min(jobs.len()) {
            scope.spawn(|| {
                while live() {
                    let Some((key, path)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                    if let Some(size) = walk(path, &live) {
                        report(key, size);
                    }
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn sums_nested_files() {
        let dir = TempDir::new("folder-size");
        dir.mkdir("a/b");
        std::fs::write(dir.path().join("x.bin"), [0u8; 10]).unwrap();
        std::fs::write(dir.path().join("a/y.bin"), [0u8; 20]).unwrap();
        std::fs::write(dir.path().join("a/b/z.bin"), [0u8; 30]).unwrap();
        assert_eq!(walk(dir.path(), &|| false), Some(60));
        assert_eq!(walk(&dir.path().join("missing"), &|| false), Some(0));
    }

    #[test]
    fn a_cancelled_walk_gives_no_total() {
        let dir = TempDir::new("folder-size-cancel");
        assert_eq!(walk(dir.path(), &|| true), None);
    }
}
