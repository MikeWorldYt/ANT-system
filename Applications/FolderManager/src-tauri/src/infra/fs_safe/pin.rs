// Holds the folders above a path open while it changes, so none can be renamed or swapped for a link between the re-check and the change.
use std::fs::File;
use std::path::Path;
#[cfg(windows)]
use std::path::Component;

#[cfg(windows)]
use crate::domain::error::FmError;
use crate::domain::error::R;

// On other systems an open folder can still be renamed, so it holds nothing and the re-check alone guards the path.
#[must_use = "the folders stay held only while this lives"]
#[derive(Default)]
pub(crate) struct LinkPin {
    _held: Vec<File>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Upto {
    Above,
    Looked,
    Held,
}

pub(crate) fn pin_links(root: &Path, path: &Path) -> R<LinkPin> {
    pin(root, path, Upto::Looked)
}

// A source from another app may itself be a link, which a move takes as it is, so only the folders above it are checked.
pub(crate) fn pin_above(root: &Path, path: &Path) -> R<LinkPin> {
    pin(root, path, Upto::Above)
}

// For a folder things land in under names picked later: it is held too, since nothing renames or deletes it.
pub(crate) fn pin_into(root: &Path, dir: &Path) -> R<LinkPin> {
    pin(root, dir, Upto::Held)
}

#[cfg(not(windows))]
fn pin(root: &Path, path: &Path, upto: Upto) -> R<LinkPin> {
    let checked = if upto != Upto::Above || path == root { path } else { path.parent().unwrap_or(path) };
    super::recheck_links(root, checked).map(|()| LinkPin::default())
}

// Each folder is opened as itself, never through a link, and judged on that handle; the last part is only looked at, since the change renames or deletes it.
#[cfg(windows)]
fn pin(root: &Path, path: &Path, upto: Upto) -> R<LinkPin> {
    let Ok(inside) = path.strip_prefix(root) else {
        return Err(FmError::InvalidPath { rel_parts: Vec::new(), reason: format!("{} is outside the storage", path.display()) });
    };
    let rel_parts: Vec<String> = inside.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    if inside.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(FmError::InvalidPath { rel_parts, reason: "not a plain path below the storage".to_string() });
    }
    let mut held = Vec::new();
    if rel_parts.is_empty() {
        return Ok(LinkPin { _held: held });
    }
    held.extend(open(root, true)?);
    let mut current = root.to_path_buf();
    for (i, part) in rel_parts.iter().enumerate() {
        let last = i + 1 == rel_parts.len();
        if last && upto == Upto::Above {
            break;
        }
        let hold = !last || upto == Upto::Held;
        current.push(part);
        let Some(file) = open(&current, hold)? else { break };
        let meta = file.metadata().map_err(|e| super::io_err("inspect path", &current, &e))?;
        if super::redirects(&current, &meta)? {
            return Err(FmError::InvalidPath { rel_parts: rel_parts.clone(), reason: format!("{part} is a link or junction") });
        }
        if hold {
            held.push(file);
        }
    }
    Ok(LinkPin { _held: held })
}

#[cfg(windows)]
fn open(path: &Path, hold: bool) -> R<Option<File>> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE};
    // Windows only enforces the sharing mode of a handle with data access, so a held folder asks for traverse; leaving out FILE_SHARE_DELETE blocks its rename and delete.
    let (access, share) = if hold { (FILE_TRAVERSE | FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE) } else { (FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE) };
    let opened = std::fs::OpenOptions::new().access_mode(access).share_mode(share).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(path);
    match opened {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(super::io_err("hold folder", path, &e)),
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use std::fs;

    use super::*;
    use crate::domain::error::FmError;
    #[cfg(windows)]
    use crate::test_support::{junction, names};
    use crate::test_support::TempDir;

    #[test]
    fn plain_folders_a_missing_tail_and_the_root_pass() {
        let dir = TempDir::new("pin-plain");
        dir.mkdir("01.A/02.B");
        assert!(pin_links(dir.path(), &dir.path().join("01.A/02.B")).is_ok());
        assert!(pin_links(dir.path(), &dir.path().join("01.A/03.New/04.Deeper")).is_ok());
        assert!(pin_links(dir.path(), dir.path()).is_ok());
        let outside = TempDir::new("pin-plain-elsewhere");
        assert!(matches!(pin_links(dir.path(), outside.path()), Err(FmError::InvalidPath { .. })));
    }

    #[cfg(windows)]
    #[test]
    fn a_held_folder_cannot_be_renamed_or_swapped_until_released() {
        let dir = TempDir::new("pin-hold");
        dir.mkdir("01.A/02.B");
        let p = |n: &str| dir.path().join(n);
        let pin = pin_links(dir.path(), &p("01.A/02.B/03.New")).unwrap();
        assert!(fs::rename(p("01.A"), p("01.Old")).is_err());
        assert!(fs::rename(p("01.A/02.B"), p("01.A/02.Old")).is_err());
        assert!(fs::remove_dir_all(p("01.A")).is_err() && p("01.A/02.B").is_dir());
        fs::create_dir(p("01.A/02.B/03.New")).unwrap();
        drop(pin);
        fs::rename(p("01.A"), p("01.Old")).unwrap();
        assert!(p("01.Old/02.B/03.New").is_dir());
    }

    #[cfg(windows)]
    #[test]
    fn the_last_part_stays_free_to_rename_or_delete() {
        let dir = TempDir::new("pin-leaf");
        dir.mkdir("01.A/02.B");
        dir.mkdir("01.A/03.C");
        let p = |n: &str| dir.path().join(n);
        let _from = pin_links(dir.path(), &p("01.A/02.B")).unwrap();
        let _to = pin_links(dir.path(), &p("01.A/03.C/02.B")).unwrap();
        fs::rename(p("01.A/02.B"), p("01.A/03.C/02.B")).unwrap();
        fs::remove_dir(p("01.A/03.C/02.B")).unwrap();
        assert!(names(&p("01.A/03.C")).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_pinned_to_land_in_is_held_itself_yet_takes_new_entries() {
        let dir = TempDir::new("pin-into");
        dir.mkdir("01.A/02.B");
        let p = |n: &str| dir.path().join(n);
        let pin = pin_into(dir.path(), &p("01.A/02.B")).unwrap();
        assert!(fs::rename(p("01.A/02.B"), p("01.A/02.Old")).is_err());
        fs::write(p("01.A/02.B/a.txt"), "a").unwrap();
        fs::create_dir(p("01.A/02.B/03.C")).unwrap();
        drop(pin);
        fs::rename(p("01.A/02.B"), p("01.A/02.Old")).unwrap();
        assert_eq!(names(&p("01.A/02.Old")), ["03.C", "a.txt"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_on_the_way_or_at_the_end_is_refused_but_a_linked_source_is_taken_as_it_is() {
        let dir = TempDir::new("pin-junction");
        let outside = TempDir::new("pin-junction-outside");
        let link = dir.path().join("linked");
        if !junction(&link, outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        let refused = |r: R<LinkPin>| matches!(r, Err(FmError::InvalidPath { reason, .. }) if reason.contains("linked"));
        assert!(refused(pin_links(dir.path(), &link.join("new"))));
        assert!(refused(pin_links(dir.path(), &link)));
        assert!(refused(pin_above(dir.path(), &link.join("a.txt"))));
        assert!(pin_above(dir.path(), &link).is_ok());
        assert!(names(outside.path()).is_empty());
        fs::remove_dir(&link).unwrap();
    }
}
