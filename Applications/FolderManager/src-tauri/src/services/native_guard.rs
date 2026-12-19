// Native folders sit outside the storage's lock, so each change walks its path again and keeps off the system folder itself and the storage's app folders.
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{io_err, pin_above, pin_links, LinkPin};
use crate::services::downloads::path_of;
use crate::services::mutations::belongs_to_app;

// An item below the native folder; the folder itself belongs to the system.
pub fn item_of(base: &Path, rel: &[String]) -> R<PathBuf> {
    if rel.is_empty() {
        return Err(FmError::InvalidPath { rel_parts: Vec::new(), reason: "the system folder itself cannot be changed".to_string() });
    }
    path_of(base, rel)
}

pub fn guard_target(storage: Option<&Path>, path: &Path) -> R<()> {
    guard(storage, path, false)
}

// A source that holds the open storage would carry the storage away with it.
pub fn guard_source(storage: Option<&Path>, path: &Path) -> R<()> {
    guard(storage, path, true)
}

// The storage's settings, backups and .ant folders change only through the storage, whichever native folder shows them; a path not there yet has nothing to protect.
fn guard(storage: Option<&Path>, path: &Path, source: bool) -> R<()> {
    let Some(storage) = storage else { return Ok(()) };
    let real = match fs::canonicalize(path) {
        Ok(real) => real,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_err("resolve path", path, &e)),
    };
    let storage = fs::canonicalize(storage).map_err(|e| io_err("resolve storage", storage, &e))?;
    let refuse = |why: &str| FmError::InvalidPath { rel_parts: Vec::new(), reason: format!("{} cannot be changed here: {why}", path.display()) };
    if belongs_to_app(&storage, &real) {
        return Err(refuse("it belongs to Folder Manager"));
    }
    if source && storage.starts_with(&real) {
        return Err(refuse("it holds the open storage"));
    }
    Ok(())
}

// A source is walked again and its folders held from the deepest of these folders holding it; one from another app is that app's to guard.
pub(crate) fn pin_inside(roots: &[PathBuf], path: &Path) -> R<LinkPin> {
    let Some(parent) = path.parent() else { return Ok(LinkPin::default()) };
    match roots.iter().filter(|root| parent.starts_with(root)).max_by_key(|root| root.components().count()) {
        Some(root) => pin_above(root, path),
        None => Ok(LinkPin::default()),
    }
}

// Sizing a large batch takes a while, so each item is walked again right before the Recycle Bin gets the batch, and the folders above it stay held until the shell is done.
pub fn recycle_checked(base: &Path, paths: &[PathBuf], recycle: impl FnOnce(&[PathBuf]) -> Vec<Result<(), String>>) -> Vec<Result<(), String>> {
    // An item inside another of the batch is only checked, since holding the folders above it would keep the outer one from going.
    let nested = |p: &PathBuf| paths.iter().any(|q| q != p && p.starts_with(q));
    let checks: Vec<Result<LinkPin, String>> = paths.iter().map(|p| pin_links(base, p).map(|pin| if nested(p) { LinkPin::default() } else { pin }).map_err(|e| e.to_string())).collect();
    let fit: Vec<PathBuf> = paths.iter().zip(&checks).filter(|(_, c)| c.is_ok()).map(|(p, _)| p.clone()).collect();
    let mut sent = recycle(&fit).into_iter();
    checks.into_iter().map(|c| c.and_then(|_pin| sent.next().unwrap_or_else(|| Err("the Recycle Bin gave no answer".to_string())))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::config::{DATA_DIR, SETTINGS_FOLDER};
    use crate::test_support::{rel, TempDir};

    #[test]
    fn the_system_folder_itself_is_never_an_item() {
        let dir = TempDir::new("native-item");
        assert!(matches!(item_of(dir.path(), &[]), Err(FmError::InvalidPath { .. })));
        assert_eq!(item_of(dir.path(), &rel(&["a.txt"])).unwrap(), dir.path().join("a.txt"));
    }

    #[test]
    fn the_storage_and_its_app_folders_are_off_limits_but_its_nodes_are_not() {
        let docs = TempDir::new("native-guard");
        let storage = docs.path().join("Store");
        for d in [SETTINGS_FOLDER, DATA_DIR, "100.A"] {
            fs::create_dir_all(storage.join(d)).unwrap();
        }
        let s = Some(storage.as_path());
        assert!(guard_target(s, &storage.join(SETTINGS_FOLDER)).is_err());
        assert!(guard_target(s, &storage.join(DATA_DIR)).is_err());
        assert!(guard_target(s, &storage.join("100.A")).is_ok() && guard_target(s, docs.path()).is_ok());
        assert!(guard_source(s, &storage).is_err() && guard_source(s, docs.path()).is_err());
        assert!(guard_source(s, &storage.join("100.A")).is_ok() && guard_source(s, &docs.path().join("missing")).is_ok());
        assert!(guard_source(None, &storage).is_ok());
    }

    #[test]
    fn a_refused_item_stays_out_of_the_batch_and_the_rest_keep_their_order() {
        let dir = TempDir::new("native-recycle");
        let paths = [dir.path().join("a.txt"), PathBuf::from("elsewhere.txt"), dir.path().join("b.txt")];
        let mut sent = Vec::new();
        let results = recycle_checked(dir.path(), &paths, |batch| {
            sent.extend_from_slice(batch);
            batch.iter().map(|_| Ok(())).collect()
        });
        assert_eq!(sent, [paths[0].clone(), paths[2].clone()]);
        assert!(results[0].is_ok() && results[1].is_err() && results[2].is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn a_source_behind_a_junction_is_refused_from_its_deepest_root() {
        let dir = TempDir::new("native-inside");
        let outside = TempDir::new("native-inside-outside");
        let link = dir.path().join("linked");
        if !crate::test_support::junction(&link, outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        let roots = [dir.path().to_path_buf()];
        assert!(matches!(pin_inside(&roots, &link.join("a.txt")), Err(FmError::InvalidPath { .. })));
        assert!(pin_inside(&roots, &dir.path().join("a.txt")).is_ok());
        assert!(pin_inside(&roots, &outside.path().join("a.txt")).is_ok());
        assert!(pin_inside(&roots, &link).is_ok());
        fs::remove_dir(&link).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn the_folders_above_a_batch_stay_held_while_the_recycle_bin_runs_and_nested_items_still_go() {
        let dir = TempDir::new("native-recycle-held");
        dir.mkdir("a/b/c");
        let p = |n: &str| dir.path().join(n);
        let paths = [p("a/b"), p("a/b/c")];
        let results = recycle_checked(dir.path(), &paths, |batch| {
            assert!(fs::rename(p("a"), p("swapped")).is_err());
            batch.iter().map(|path| fs::remove_dir_all(path).or_else(|e| if path.exists() { Err(e) } else { Ok(()) }).map_err(|e| e.to_string())).collect()
        });
        assert!(results.iter().all(Result::is_ok), "{results:?}");
        assert!(!p("a/b").exists());
        fs::rename(p("a"), p("swapped")).unwrap();
    }
}
