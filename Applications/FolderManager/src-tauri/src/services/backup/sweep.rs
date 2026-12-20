// Keeps the backup folder small: drops what killed runs left behind and the backups past the retention count.
use std::fs;
use std::path::Path;
use std::time::Duration;

use super::{entries, valid_name};
use crate::domain::error::R;
use crate::infra::fs_safe::{dir_entries, io_err, recheck_links};
use crate::services::debug_log::valid_stamp;

// Another process may still be writing, so only what sat untouched this long counts as a leftover.
pub(super) const STALE_AFTER: Duration = Duration::from_secs(3600);

fn leftover_dir(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('.') else { return false };
    ["_staging", "_restore"].iter().any(|tail| rest.strip_suffix(tail).is_some_and(valid_stamp))
}

fn leftover_part(name: &str) -> bool {
    name.strip_suffix(".part").is_some_and(valid_name)
}

pub(super) fn clear_leftovers(dir: &Path, stale_after: Duration) -> R<()> {
    for entry in dir_entries(dir, "read folder")? {
        let entry = entry?;
        let (name, path) = (entry.file_name().to_string_lossy().into_owned(), entry.path());
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if !meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age >= stale_after) {
            continue;
        }
        let folder = meta.is_dir() && leftover_dir(&name);
        if !folder && !(meta.is_file() && leftover_part(&name)) {
            continue;
        }
        let removed = recheck_links(dir, &path).and_then(|()| (if folder { fs::remove_dir_all(&path) } else { fs::remove_file(&path) }).map_err(|e| io_err("delete leftover", &path, &e)));
        if let Err(e) = removed {
            crate::log_error!("Could not remove {}: {e}", path.display());
        }
    }
    Ok(())
}

// `current` is the backup just made, so it stays even when its name does not sort among the newest.
pub(super) fn keep_newest(dir: &Path, keep: usize, current: &Path) -> R<()> {
    for old in entries(dir)?.iter().filter(|e| Path::new(&e.path) != current).skip(keep.saturating_sub(1)) {
        let path = Path::new(&old.path);
        if let Err(e) = recheck_links(dir, path).and_then(|()| fs::remove_file(path).map_err(|e| io_err("delete backup", path, &e))) {
            crate::log_error!("Could not remove {}: {e}", old.path);
        }
    }
    Ok(())
}
