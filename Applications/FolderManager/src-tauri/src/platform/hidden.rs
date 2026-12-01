// Hides or shows folders to the OS file manager without renaming them: the Hidden attribute on Windows, `chflags` on macOS, the `.hidden` list on Linux.
use std::ffi::OsString;
use std::fs::Metadata;
use std::io;
use std::path::Path;

use crate::domain::config::{DATA_DIR, HIDDEN_LIST_FILE};
use crate::infra::fs_safe::is_link;

// `recursive` also marks everything below the folder, as Explorer's "subfolders and files" answer does; links are not followed.
pub fn set(path: &Path, on: bool, recursive: bool) -> io::Result<()> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else { return Err(io::ErrorKind::InvalidInput.into()) };
    mark_level(parent, &[name.to_os_string()], on)?;
    if !recursive {
        return Ok(());
    }
    let mut failures = Vec::new();
    descend(path, on, &mut failures);
    match failures.split_first() {
        None => Ok(()),
        Some((first, [])) => Err(io::Error::other(first.clone())),
        Some((first, rest)) => Err(io::Error::other(format!("{first} (and {} more)", rest.len()))),
    }
}

// One level at a time, so a `.hidden` list is written once per folder instead of once per child.
fn descend(dir: &Path, on: bool, failures: &mut Vec<String>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => return failures.push(format!("{}: {e}", dir.display())),
    };
    let (mut names, mut folders) = (Vec::new(), Vec::new());
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                failures.push(format!("{}: {e}", dir.display()));
                continue;
            }
        };
        let name = entry.file_name();
        // The app's own marker folder stays hidden, and the list is not something to hide.
        if name.to_string_lossy().eq_ignore_ascii_case(DATA_DIR) || name == HIDDEN_LIST_FILE {
            continue;
        }
        match std::fs::symlink_metadata(entry.path()) {
            Ok(meta) if is_link(&meta) => {}
            Ok(meta) => {
                if meta.is_dir() {
                    folders.push(entry.path());
                }
                names.push(name);
            }
            Err(e) => failures.push(format!("{}: {e}", entry.path().display())),
        }
    }
    if let Err(e) = mark_level(dir, &names, on) {
        failures.push(format!("{}: {e}", dir.display()));
    }
    for folder in folders {
        descend(&folder, on, failures);
    }
}

#[cfg(windows)]
fn mark_level(dir: &Path, names: &[OsString], on: bool) -> io::Result<()> {
    let mut first = None;
    for name in names {
        if let Err(e) = super::windows::hidden_attr::set(&dir.join(name), on) {
            first.get_or_insert(e);
        }
    }
    first.map_or(Ok(()), Err)
}

#[cfg(target_os = "macos")]
fn mark_level(dir: &Path, names: &[OsString], on: bool) -> io::Result<()> {
    let mut first = None;
    for name in names {
        let path = dir.join(name);
        let done = std::process::Command::new("/usr/bin/chflags").arg(if on { "hidden" } else { "nohidden" }).arg(&path).status();
        let failure = match done {
            Ok(status) if status.success() => continue,
            Ok(status) => io::Error::other(format!("{}: chflags exited with {status}", path.display())),
            Err(e) => e,
        };
        first.get_or_insert(failure);
    }
    first.map_or(Ok(()), Err)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn mark_level(dir: &Path, names: &[OsString], on: bool) -> io::Result<()> {
    let names: Vec<String> = names.iter().map(|n| n.to_string_lossy().into_owned()).collect();
    super::hidden_list::update(dir, &names, on)
}

#[cfg(windows)]
pub fn is_hidden(_path: &Path, meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x2 != 0
}

#[cfg(target_os = "macos")]
pub fn is_hidden(path: &Path, meta: &Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    const UF_HIDDEN: u32 = 0x8000;
    meta.st_flags() & UF_HIDDEN != 0 || path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn is_hidden(path: &Path, _meta: &Metadata) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    name.starts_with('.') || path.parent().is_some_and(|dir| super::hidden_list::listed(dir, &name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn hidden(dir: &TempDir, rel: &str) -> bool {
        let path = dir.path().join(rel);
        is_hidden(&path, &std::fs::metadata(&path).unwrap())
    }

    #[test]
    fn one_folder_is_marked_and_cleared_without_touching_what_is_inside() {
        let dir = TempDir::new("hidden-set");
        dir.mkdir("A/B/C");
        std::fs::write(dir.path().join("A/B/f.txt"), "x").unwrap();
        set(&dir.path().join("A/B"), true, false).unwrap();
        assert!(hidden(&dir, "A/B") && !hidden(&dir, "A/B/C") && !hidden(&dir, "A/B/f.txt") && !hidden(&dir, "A"));
        set(&dir.path().join("A/B"), false, false).unwrap();
        assert!(!hidden(&dir, "A/B"));
    }

    #[test]
    fn a_recursive_mark_reaches_subfolders_and_files_but_not_the_ant_folder_or_the_list_itself() {
        let dir = TempDir::new("hidden-recursive");
        dir.mkdir("A/B/C");
        dir.mkdir("A/B/.ant");
        std::fs::write(dir.path().join("A/B/f.txt"), "x").unwrap();
        std::fs::write(dir.path().join("A/B/C/g.txt"), "x").unwrap();
        set(&dir.path().join("A/B"), true, true).unwrap();
        assert!(hidden(&dir, "A/B") && hidden(&dir, "A/B/C") && hidden(&dir, "A/B/f.txt") && hidden(&dir, "A/B/C/g.txt"));
        assert!(!hidden(&dir, "A"));
        set(&dir.path().join("A/B"), false, true).unwrap();
        assert!(!hidden(&dir, "A/B") && !hidden(&dir, "A/B/C") && !hidden(&dir, "A/B/f.txt") && !hidden(&dir, "A/B/C/g.txt"));
        assert!(!dir.path().join("A/.hidden").exists() && !dir.path().join("A/B/C/.hidden").exists());
    }
}
