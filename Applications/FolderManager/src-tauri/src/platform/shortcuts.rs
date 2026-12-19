// Creates the 998.Review shortcuts and reads them back: .lnk files through the Windows shell, symlinks on other systems.
use std::path::PathBuf;

// Pairs are (target folder, link path without extension); Windows gets `.lnk` files, other systems symlinks.
pub fn create_shortcuts(pairs: &[(PathBuf, PathBuf)]) -> Vec<String> {
    if pairs.is_empty() {
        return Vec::new();
    }
    platform_create(pairs)
}

// One target per link, in order; empty when a link cannot be read.
pub fn shortcut_targets(links: &[PathBuf]) -> Result<Vec<String>, String> {
    platform_targets(links)
}

#[cfg(windows)]
use crate::platform::windows::shortcuts::{platform_create, platform_targets};

// Links are symlinks here, so no .lnk file is the app's.
#[cfg(not(windows))]
fn platform_targets(links: &[PathBuf]) -> Result<Vec<String>, String> {
    Ok(vec![String::new(); links.len()])
}

#[cfg(not(windows))]
fn platform_create(pairs: &[(PathBuf, PathBuf)]) -> Vec<String> {
    let mut failures = Vec::new();
    for (target, link) in pairs {
        match std::os::unix::fs::symlink(target, link) {
            Ok(()) => {}
            // The wanted link is already there; anything else holding the name is kept and reported.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && std::fs::read_link(link).is_ok_and(|now| now == *target) => {}
            Err(e) => failures.push(format!("Shortcut not created: {}: {e}", link.display())),
        }
    }
    failures
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn a_taken_name_is_kept_and_reported_unless_it_is_already_the_wanted_link() {
        let dir = TempDir::new("symlink-taken");
        let pair = (dir.path().join("target"), dir.path().join("link"));
        assert!(create_shortcuts(std::slice::from_ref(&pair)).is_empty());
        assert!(create_shortcuts(std::slice::from_ref(&pair)).is_empty());
        std::fs::write(dir.path().join("notes"), "mine").unwrap();
        let taken = create_shortcuts(&[(pair.0.clone(), dir.path().join("notes")), (dir.path().join("other"), pair.1.clone())]);
        assert_eq!(taken.len(), 2, "{taken:?}");
        assert_eq!(std::fs::read_to_string(dir.path().join("notes")).unwrap(), "mine");
        assert_eq!(std::fs::read_link(&pair.1).unwrap(), pair.0);
    }
}
