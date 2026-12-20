// Commands for the system Downloads folder and the other native folders; they take a root marker and only names below it, and never touch the storage lock.
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager};

use super::off_thread;
use super::open::{launcher, revealer};
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{pin_links, validate_component};
use crate::platform::clipboard::Paste;
use crate::platform::{clipboard, recycle::{send_many_to_recycle_bin, send_to_recycle_bin}};
use crate::services::{downloads, native_guard};
use crate::services::mutations::copy_whole;
use crate::services::preview;
use crate::services::tree::tree_node::TreeNode;

// The automations take the Downloads folder's paths as the rest of its commands do: its root name first, then the names below it.
pub(super) fn below_downloads(folder: &[String]) -> Option<&[String]> {
    folder.split_first().filter(|(first, _)| *first == downloads::ROOT).map(|(_, rest)| rest)
}

pub(super) fn base(app: &AppHandle) -> R<PathBuf> {
    base_of(app, downloads::ROOT)
}

// Each native folder resolves through Tauri's path resolver, as Downloads always has.
pub fn base_of(app: &AppHandle, root: &str) -> R<PathBuf> {
    let p = app.path();
    let dir = match root {
        downloads::ROOT => p.download_dir(),
        "::Documents" => p.document_dir(),
        "::Pictures" => p.picture_dir(),
        "::Music" => p.audio_dir(),
        "::Videos" => p.video_dir(),
        "::Desktop" => p.desktop_dir(),
        _ => return Err(FmError::NotFound { rel_parts: vec![root.to_string()] }),
    };
    dir.map_err(|e| FmError::Internal { message: format!("Could not find the {} folder: {e}", root.trim_start_matches(':')) })
}

// A whole path inside a native folder, root marker first; None when it belongs to the storage.
pub(super) fn system_path(app: &AppHandle, parts: &[String]) -> Option<R<PathBuf>> {
    downloads::split_root(parts).map(|(root, rest)| downloads::path_of(&base_of(app, root)?, rest))
}

// The calls name their folder; one that names none is Downloads, as every call was before the other folders.
fn root_of(app: &AppHandle, root: Option<String>) -> R<PathBuf> {
    base_of(app, root.as_deref().unwrap_or(downloads::ROOT))
}

// The open storage, whose app folders the native commands keep off.
pub(super) fn open_storage(app: &AppHandle) -> Option<PathBuf> {
    app.state::<crate::app::storage_session::Storage>().root().ok()
}

// Every folder a pasted or dropped source may come from, so its path is walked again from the right one.
pub(super) fn known_roots(app: &AppHandle) -> Vec<PathBuf> {
    std::iter::once(downloads::ROOT).chain(downloads::SYSTEM_ROOTS).filter_map(|r| base_of(app, r).ok()).chain(open_storage(app)).collect()
}

// The other native folders this machine has, so the root lists only those.
#[tauri::command]
pub async fn system_folders(app: AppHandle) -> R<Vec<String>> {
    off_thread(move || downloads::SYSTEM_ROOTS.iter().filter(|r| base_of(&app, r).is_ok_and(|p| p.is_dir())).map(|r| r.to_string()).collect()).await
}

#[tauri::command]
pub async fn list_downloads(app: AppHandle, root: Option<String>, rel_parts: Vec<String>) -> R<Vec<TreeNode>> {
    off_thread(move || {
        let root = root.unwrap_or_else(|| downloads::ROOT.to_string());
        downloads::list(&base_of(&app, &root)?, &root, &rel_parts)
    })
    .await?
}

// Files open with the system's default app, folders in the file manager.
#[tauri::command]
pub async fn open_download(app: AppHandle, root: Option<String>, rel_parts: Vec<String>) -> R<()> {
    off_thread(move || {
        let path = downloads::path_of(&root_of(&app, root)?, &rel_parts)?;
        if !path.exists() {
            return Err(FmError::NotFound { rel_parts });
        }
        launcher(&path).spawn().map(|_| ()).map_err(|e| FmError::Internal { message: format!("Could not open the item: {e}") })
    })
    .await?
}

#[tauri::command]
pub async fn reveal_download(app: AppHandle, root: Option<String>, rel_parts: Vec<String>) -> R<()> {
    off_thread(move || {
        let path = downloads::path_of(&root_of(&app, root)?, &rel_parts)?;
        revealer(&path).spawn().map(|_| ()).map_err(|e| FmError::Internal { message: format!("Could not open the folder: {e}") })
    })
    .await?
}

// A name already taken is refused, so a rename never replaces another download.
#[tauri::command]
pub async fn rename_download(app: AppHandle, root: Option<String>, rel_parts: Vec<String>, new_name: String) -> R<()> {
    off_thread(move || {
        let base = root_of(&app, root)?;
        let from = native_guard::item_of(&base, &rel_parts)?;
        native_guard::guard_source(open_storage(&app).as_deref(), &from)?;
        let name = new_name.trim();
        validate_component(name)?;
        let to = from.with_file_name(name);
        let same = from.to_string_lossy().eq_ignore_ascii_case(&to.to_string_lossy());
        if to.exists() && !same {
            return Err(FmError::InvalidName { name: name.to_string(), reason: "a file with this name is already there".to_string() });
        }
        let _pin = pin_links(&base, &from)?;
        std::fs::rename(&from, &to).map_err(|e| FmError::Internal { message: format!("Could not rename {}: {e}", from.display()) })
    })
    .await?
}

// Files dropped from another app are copied in, never moved: the source belongs to that app. A name already taken is skipped.
#[tauri::command]
pub async fn drop_into_downloads(app: AppHandle, root: Option<String>, rel_parts: Vec<String>, paths: Vec<PathBuf>) -> R<Vec<String>> {
    off_thread(move || {
        let root = root.unwrap_or_else(|| downloads::ROOT.to_string());
        let base = base_of(&app, &root)?;
        let dir = downloads::path_of(&base, &rel_parts)?;
        native_guard::guard_target(open_storage(&app).as_deref(), &dir)?;
        let _progress = super::transfer::track(&app, &paths, root.trim_start_matches(':'), true);
        let mut added = Vec::new();
        for path in paths.iter().filter(|p| p.is_file()) {
            let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
            let to = dir.join(&name);
            if to.exists() {
                continue;
            }
            let _pin = pin_links(&base, &to)?;
            crate::services::transfer::copy(path, &to).map_err(|e| {
                // A cancelled or failed copy leaves no half-written file behind.
                if let Err(r) = std::fs::remove_file(&to) {
                    crate::log_error!("Could not remove the partial copy {}: {r}", to.display());
                }
                FmError::Internal { message: format!("Could not copy {}: {e}", path.display()) }
            })?;
            added.push(name);
        }
        Ok(added)
    })
    .await?
}

// The first of "name", "name (2)"... not taken in the folder; a file keeps its extension after the number.
pub(super) fn free_name(dir: &Path, name: &str, file: bool) -> String {
    let (stem, ext) = match name.rfind('.').filter(|&i| file && i > 0) {
        Some(i) => name.split_at(i),
        None => (name, ""),
    };
    (1..).map(|n| if n == 1 { name.to_string() } else { format!("{stem} ({n}){ext}") }).find(|c| !dir.join(c).exists()).unwrap_or_default()
}

// Never overwrites: a name already taken gets a number, so the new folder is always a fresh one.
#[tauri::command]
pub async fn create_download_folder(app: AppHandle, root: Option<String>, rel_parts: Vec<String>, name: String) -> R<String> {
    off_thread(move || {
        let base = root_of(&app, root)?;
        let dir = downloads::path_of(&base, &rel_parts)?;
        native_guard::guard_target(open_storage(&app).as_deref(), &dir)?;
        validate_component(&name)?;
        let made = free_name(&dir, &name, false);
        let _pin = pin_links(&base, &dir.join(&made))?;
        std::fs::create_dir(dir.join(&made)).map_err(|e| FmError::Internal { message: format!("Could not create the folder {made}: {e}") })?;
        Ok(made)
    })
    .await?
}

// What the clipboard holds is copied, or moved after a cut; a name already taken gets a number, so nothing is replaced.
#[tauri::command]
pub async fn paste_into_downloads(app: AppHandle, root: Option<String>, rel_parts: Vec<String>) -> R<Vec<String>> {
    off_thread(move || {
        let root = root.unwrap_or_else(|| downloads::ROOT.to_string());
        let base = base_of(&app, &root)?;
        let dir = downloads::path_of(&base, &rel_parts)?;
        let storage = open_storage(&app);
        native_guard::guard_target(storage.as_deref(), &dir)?;
        let Paste { paths, copy } = clipboard::paste_plan(clipboard::read()?)?;
        let _progress = super::transfer::track(&app, &paths, root.trim_start_matches(':'), copy);
        let roots = known_roots(&app);
        let mut added = Vec::new();
        for from in &paths {
            let Some(name) = from.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
            if dir.starts_with(from) {
                return Err(FmError::InvalidName { name, reason: "a folder cannot be pasted into itself".to_string() });
            }
            if !copy && from.parent() == Some(dir.as_path()) {
                continue;
            }
            if !copy {
                native_guard::guard_source(storage.as_deref(), from)?;
            }
            let made = free_name(&dir, &name, from.is_file());
            let _pins = (pin_links(&base, &dir.join(&made))?, native_guard::pin_inside(&roots, from)?);
            place_pasted(from, &dir.join(&made), copy, (&base, &roots))?;
            added.push(made);
        }
        Ok(added)
    })
    .await?
}

// A cut tries a plain rename first; across drives it becomes a copy whose original then goes to the Recycle Bin.
pub(super) fn place_pasted(from: &Path, to: &Path, copy: bool, (base, roots): (&Path, &[PathBuf])) -> R<()> {
    if !copy && std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let copied = if from.is_dir() {
        copy_whole(from, to)
    } else {
        crate::services::transfer::copy(from, to).map(|_| ()).map_err(|e| {
            // A cancelled or failed copy leaves no half-written file behind.
            if let Err(r) = std::fs::remove_file(to) {
                crate::log_error!("Could not remove the partial copy {}: {r}", to.display());
            }
            e.to_string()
        })
    };
    copied.map_err(|e| FmError::Internal { message: format!("Could not copy {}: {e}", from.display()) })?;
    if copy {
        return Ok(());
    }
    recycle_original(from, to, (base, roots), send_to_recycle_bin)
}

// The copy can take long enough for a folder on either path to become a link, so both are walked again; the copy stays when the original is kept.
// The shell's Recycle Bin takes a path, not a handle, so the original itself is only re-checked; the folders above both stay held while it goes.
fn recycle_original(from: &Path, to: &Path, (base, roots): (&Path, &[PathBuf]), recycle: impl FnOnce(&Path) -> Result<(), String>) -> R<()> {
    let kept = |e: &dyn std::fmt::Display| FmError::Internal { message: format!("Copied {}, but the original could not be removed: {e}", from.display()) };
    let _pins = pin_links(base, to).and_then(|to_pin| native_guard::pin_inside(roots, from).map(|from_pin| (to_pin, from_pin))).map_err(|e| kept(&e))?;
    recycle(from).map_err(|e| kept(&e))
}

#[tauri::command]
pub async fn delete_downloads(app: AppHandle, root: Option<String>, targets: Vec<Vec<String>>) -> R<()> {
    off_thread(move || {
        let base = root_of(&app, root)?;
        let storage = open_storage(&app);
        let paths = targets.iter().map(|rel| native_guard::item_of(&base, rel)).collect::<R<Vec<PathBuf>>>()?;
        paths.iter().try_for_each(|path| native_guard::guard_source(storage.as_deref(), path))?;
        super::transfer::recycle_tracked_all(&paths, |batch| native_guard::recycle_checked(&base, batch, send_many_to_recycle_bin)).map_err(|message| FmError::Internal { message })
    })
    .await?
}

// A cut pasted into the storage moves the files there; the originals go to the Recycle Bin, as with a drag.
#[tauri::command]
pub async fn copy_downloads(app: AppHandle, root: Option<String>, targets: Vec<Vec<String>>, cut: bool) -> R<()> {
    off_thread(move || {
        let base = root_of(&app, root)?;
        // A cut moves its items at the paste, so the system folder itself is never one of them.
        let pick = |rel: &Vec<String>| if cut { native_guard::item_of(&base, rel) } else { downloads::path_of(&base, rel) };
        let paths = targets.iter().map(pick).collect::<R<Vec<PathBuf>>>()?;
        clipboard::write(&paths, clipboard::drop_effect(cut))
    })
    .await?
}

#[tauri::command]
pub async fn download_image(app: AppHandle, root: Option<String>, rel_parts: Vec<String>, large: bool, preview: Option<bool>) -> R<Option<String>> {
    off_thread(move || {
        let path = downloads::path_of(&root_of(&app, root)?, &rel_parts)?;
        if !path.is_file() {
            return Ok(None);
        }
        if preview == Some(true) { preview::preview_image(&path) } else { preview::file_image(&path, large) }
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn a_plain_cut_recycles_the_original_after_the_copy() {
        let dir = TempDir::new("paste-recycle");
        dir.mkdir("src");
        dir.mkdir("dst");
        std::fs::write(dir.path().join("src/a.txt"), "a").unwrap();
        std::fs::write(dir.path().join("dst/a.txt"), "a").unwrap();
        let roots = [dir.path().to_path_buf()];
        recycle_original(&dir.path().join("src/a.txt"), &dir.path().join("dst/a.txt"), (dir.path(), &roots), |p| std::fs::remove_file(p).map_err(|e| e.to_string())).unwrap();
        assert!(!dir.path().join("src/a.txt").exists() && dir.path().join("dst/a.txt").is_file());
    }

    #[cfg(windows)]
    #[test]
    fn the_folders_above_both_paths_stay_held_while_the_original_goes() {
        let dir = TempDir::new("paste-held");
        dir.mkdir("src");
        dir.mkdir("dst");
        let p = |n: &str| dir.path().join(n);
        std::fs::write(p("src/a.txt"), "a").unwrap();
        std::fs::write(p("dst/a.txt"), "a").unwrap();
        recycle_original(&p("src/a.txt"), &p("dst/a.txt"), (dir.path(), &[dir.path().to_path_buf()]), |from| {
            assert!(std::fs::rename(p("src"), p("moved")).is_err() && std::fs::rename(p("dst"), p("moved")).is_err());
            std::fs::remove_file(from).map_err(|e| e.to_string())
        })
        .unwrap();
        assert!(!p("src/a.txt").exists());
        std::fs::rename(p("src"), p("moved")).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_destination_turned_into_a_link_during_the_copy_keeps_the_original() {
        let dir = TempDir::new("paste-junction-to");
        let outside = TempDir::new("paste-junction-to-outside");
        dir.mkdir("src");
        let from = dir.path().join("src/a.txt");
        std::fs::write(&from, "a").unwrap();
        let dst = dir.path().join("dst");
        if !crate::test_support::junction(&dst, outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        let err = recycle_original(&from, &dst.join("a.txt"), (dir.path(), &[dir.path().to_path_buf()]), crate::test_support::ok_recycle).unwrap_err();
        assert!(matches!(&err, FmError::Internal { message } if message.contains("original could not be removed")), "{err:?}");
        assert!(from.is_file());
        std::fs::remove_dir(&dst).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_source_folder_turned_into_a_link_during_the_copy_is_not_recycled() {
        let dir = TempDir::new("paste-junction-from");
        let outside = TempDir::new("paste-junction-from-outside");
        std::fs::write(outside.path().join("a.txt"), "a").unwrap();
        let swapped = dir.path().join("swapped");
        if !crate::test_support::junction(&swapped, outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        let err = recycle_original(&swapped.join("a.txt"), &dir.path().join("a.txt"), (dir.path(), &[dir.path().to_path_buf()]), crate::test_support::ok_recycle).unwrap_err();
        assert!(matches!(err, FmError::Internal { .. }), "{err:?}");
        assert!(outside.path().join("a.txt").is_file());
        std::fs::remove_dir(&swapped).unwrap();
    }
}
