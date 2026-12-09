// Moves or copies items dropped on a native folder into it, from the storage, another native folder or another app.
use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, Manager};

use super::downloads::{base_of, free_name, place_pasted};
use super::drag_out::leaving;
use super::off_thread;
use crate::domain::error::{FmError, R};
use crate::services::{downloads, ops_log};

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
        let dir = downloads::path_of(&base_of(&app, &root)?, &rel_parts)?;
        if !dir.is_dir() {
            return Err(FmError::NotFound { rel_parts });
        }
        let _progress = super::transfer::track(&app, &from, root.trim_start_matches(':'), copy);
        let outcome = place_all(&from, &dir, copy);
        if let (Ok(storage), false) = (app.state::<crate::app::storage_session::Storage>().root(), outcome.placed.is_empty()) {
            let names: Vec<String> = outcome.placed.iter().map(|p| ops_log::rel(&storage, &from[p.source])).collect();
            ops_log::record(&storage, if copy { "native folder (copy)" } else { "native folder (move)" }, &names.join(", "));
        }
        Ok(outcome)
    })
    .await?
}

// One item that cannot go does not stop the rest.
fn place_all(from: &[PathBuf], dir: &Path, copy: bool) -> NativeOutcome {
    let mut outcome = NativeOutcome { placed: Vec::new(), failures: Vec::new() };
    for (source, path) in from.iter().enumerate() {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        if dir.starts_with(path) {
            outcome.failures.push(format!("\"{name}\" cannot go inside itself"));
            continue;
        }
        let made = free_name(dir, &name, path.is_file());
        let to = dir.join(&made);
        match place_pasted(path, &to, copy) {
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

    #[test]
    fn a_taken_name_gets_a_number_and_a_folder_never_goes_inside_itself() {
        let storage = academic("native-move");
        let dir = storage.path().join("to");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "old").unwrap();
        let file = storage.path().join("a.txt");
        std::fs::write(&file, "new").unwrap();
        let outcome = place_all(&[dir.clone(), file.clone()], &dir, false);
        assert_eq!((outcome.failures.len(), outcome.placed[0].source, outcome.placed[0].name.as_str()), (1, 1, "a (2).txt"));
        assert!(!file.exists());
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "old");
        assert_eq!(std::fs::read_to_string(dir.join("a (2).txt")).unwrap(), "new");
    }
}
