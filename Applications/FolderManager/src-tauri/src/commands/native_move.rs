// Moves or copies items dropped on a native folder into it, from the storage, another native folder or another app.
use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, Manager};

use super::downloads::{base_of, free_name, known_roots, open_storage, place_pasted};
use super::drag_out::leaving;
use super::off_thread;
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{pin_links, LinkPin};
use crate::services::{downloads, native_guard, ops_log};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePlaced {
    // Its position among the sources, so the window knows which ones left.
    source: usize,
    name: String,
    path: String,
}

#[derive(Debug, Serialize)]
pub struct NativeOutcome {
    placed: Vec<NativePlaced>,
    failures: Vec<String>,
}

// `paths` come from another app and are only ever copied: the originals belong to that app.
#[tauri::command]
pub async fn place_in_native(app: AppHandle, root: String, rel_parts: Vec<String>, sources: Vec<Vec<String>>, paths: Vec<PathBuf>, copy: bool) -> R<NativeOutcome> {
    let copy = copy || !paths.is_empty();
    let mut from = leaving(&app, sources).await?.0;
    from.extend(paths);
    off_thread(move || {
        let base = base_of(&app, &root)?;
        let dir = downloads::path_of(&base, &rel_parts)?;
        if !dir.is_dir() {
            return Err(FmError::NotFound { rel_parts });
        }
        let storage = open_storage(&app);
        native_guard::guard_target(storage.as_deref(), &dir)?;
        let _progress = super::transfer::track(&app, &from, root.trim_start_matches(':'), copy);
        let guard = Guard { base: &base, roots: known_roots(&app), storage };
        let outcome = place_all(&from, &dir, copy, &guard);
        if let (Ok(storage), false) = (app.state::<crate::app::storage_session::Storage>().root(), outcome.placed.is_empty()) {
            let names: Vec<String> = outcome.placed.iter().map(|p| ops_log::rel(&storage, &from[p.source])).collect();
            ops_log::record(&storage, if copy { "native folder (copy)" } else { "native folder (move)" }, &names.join(", "));
        }
        Ok(outcome)
    })
    .await?
}

// What each item is checked against right before it moves: the native folder it lands in, the folders sources come from and the open storage.
struct Guard<'a> {
    base: &'a Path,
    roots: Vec<PathBuf>,
    storage: Option<PathBuf>,
}

impl Guard<'_> {
    fn check(&self, path: &Path, to: &Path, copy: bool) -> R<(LinkPin, LinkPin)> {
        if !copy {
            native_guard::guard_source(self.storage.as_deref(), path)?;
        }
        Ok((pin_links(self.base, to)?, native_guard::pin_inside(&self.roots, path)?))
    }
}

// One item that cannot go does not stop the rest.
fn place_all(from: &[PathBuf], dir: &Path, copy: bool, guard: &Guard) -> NativeOutcome {
    let mut outcome = NativeOutcome { placed: Vec::new(), failures: Vec::new() };
    for (source, path) in from.iter().enumerate() {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        if dir.starts_with(path) {
            outcome.failures.push(format!("\"{name}\" cannot go inside itself"));
            continue;
        }
        let made = free_name(dir, &name, path.is_file());
        let to = dir.join(&made);
        match guard.check(path, &to, copy).and_then(|_pins| place_pasted(path, &to, copy, (guard.base, &guard.roots))) {
            Ok(()) => outcome.placed.push(NativePlaced { source, name: made, path: to.to_string_lossy().into_owned() }),
            Err(e) => outcome.failures.push(e.to_string()),
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::academic;

    fn guard(base: &Path) -> Guard<'_> {
        Guard { base, roots: vec![base.to_path_buf()], storage: None }
    }

    #[test]
    fn a_taken_name_gets_a_number_and_a_folder_never_goes_inside_itself() {
        let storage = academic("native-move");
        let dir = storage.path().join("to");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "old").unwrap();
        let file = storage.path().join("a.txt");
        std::fs::write(&file, "new").unwrap();
        let outcome = place_all(&[dir.clone(), file.clone()], &dir, false, &guard(storage.path()));
        assert_eq!((outcome.failures.len(), outcome.placed[0].source, outcome.placed[0].name.as_str()), (1, 1, "a (2).txt"));
        assert!(!file.exists());
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "old");
        assert_eq!(std::fs::read_to_string(dir.join("a (2).txt")).unwrap(), "new");
    }

    #[cfg(windows)]
    #[test]
    fn a_destination_swapped_for_a_junction_takes_nothing() {
        let base = crate::test_support::TempDir::new("native-move-junction");
        let outside = crate::test_support::TempDir::new("native-move-junction-outside");
        let dir = base.path().join("to");
        if !crate::test_support::junction(&dir, outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        let file = base.path().join("a.txt");
        std::fs::write(&file, "keep").unwrap();
        let outcome = place_all(std::slice::from_ref(&file), &dir, false, &guard(base.path()));
        assert!(outcome.placed.is_empty() && outcome.failures.len() == 1, "{:?}", outcome.failures);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "keep");
        assert!(crate::test_support::names(outside.path()).is_empty());
        std::fs::remove_dir(&dir).unwrap();
    }
}
