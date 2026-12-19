// Re-walks a path right before a move or delete, since a folder can be swapped for a link after `resolve` checked it.
use std::fs;
use std::path::Path;

use super::{io_err, redirects};
use crate::domain::error::{FmError, R};

// Only the parts inside the storage are walked, as `resolve` does, and a missing tail is a destination still to be made.
pub(crate) fn recheck_links(root: &Path, path: &Path) -> R<()> {
    let Ok(inside) = path.strip_prefix(root) else {
        return Err(FmError::InvalidPath { rel_parts: Vec::new(), reason: format!("{} is outside the storage", path.display()) });
    };
    let rel_parts: Vec<String> = inside.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let mut current = root.to_path_buf();
    for part in &rel_parts {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(meta) if redirects(&current, &meta)? => {
                return Err(FmError::InvalidPath { rel_parts: rel_parts.clone(), reason: format!("{part} is a link or junction") });
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(io_err("inspect path", &current, &e)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn plain_folders_and_a_missing_destination_pass() {
        let dir = TempDir::new("recheck-plain");
        dir.mkdir("01.A/02.B");
        assert!(recheck_links(dir.path(), &dir.path().join("01.A").join("02.B")).is_ok());
        assert!(recheck_links(dir.path(), &dir.path().join("01.A").join("03.New")).is_ok());
        assert!(recheck_links(dir.path(), dir.path()).is_ok());
    }

    #[test]
    fn a_path_outside_the_storage_is_refused() {
        let dir = TempDir::new("recheck-root");
        let outside = TempDir::new("recheck-elsewhere");
        let err = recheck_links(dir.path(), outside.path()).unwrap_err();
        assert!(matches!(err, FmError::InvalidPath { .. }), "{err:?}");
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_swapped_for_a_junction_after_resolve_is_refused() {
        let dir = TempDir::new("recheck-swap");
        let outside = TempDir::new("recheck-swap-outside");
        fs::create_dir(outside.path().join("02.B")).unwrap();
        dir.mkdir("01.A/02.B");
        let path = crate::infra::fs_safe::resolve(dir.path(), &crate::test_support::rel(&["01.A", "02.B"])).unwrap();
        fs::remove_dir_all(dir.path().join("01.A")).unwrap();
        if !crate::test_support::junction(&dir.path().join("01.A"), outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        let err = recheck_links(dir.path(), &path).unwrap_err();
        assert!(matches!(&err, FmError::InvalidPath { reason, .. } if reason.contains("01.A")), "{err:?}");
        assert!(outside.path().join("02.B").is_dir());
        fs::remove_dir(dir.path().join("01.A")).unwrap();
    }
}
