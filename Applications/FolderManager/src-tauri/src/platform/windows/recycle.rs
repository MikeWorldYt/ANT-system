// Sends a deleted folder or file to the Recycle Bin from where it sits, so a restore puts it back in place.
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};

use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW};

// Only the permanent-delete warning is left, for an item too big for the Recycle Bin.
const FLAGS: u16 = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_NOERRORUI | FOF_SILENT) as u16;
// DRIVE_FIXED from GetDriveTypeW, kept here so no other windows-sys feature is needed.
const DRIVE_FIXED: u32 = 3;

// The shell refuses \\?\ paths, and without the prefix Windows rewrites a name like "notes." into what may be another file.
fn shell_path(path: &Path) -> Result<PathBuf, String> {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else { return Ok(path.to_path_buf()) };
    let mut plain = match prefix.kind() {
        Prefix::VerbatimDisk(drive) => PathBuf::from(format!("{}:", char::from(drive))),
        Prefix::VerbatimUNC(host, share) => {
            let mut root = std::ffi::OsString::from(r"\\");
            root.push(host);
            root.push(r"\");
            root.push(share);
            PathBuf::from(root)
        }
        _ => return Ok(path.to_path_buf()),
    };
    plain.extend(parts);
    match std::path::absolute(&plain) {
        Ok(full) if full == plain => Ok(plain),
        _ => Err(format!("{} cannot be sent to the Recycle Bin", path.display())),
    }
}

fn drive_root(path: &Path) -> PathBuf {
    path.components().take_while(|c| matches!(c, Component::Prefix(_) | Component::RootDir)).collect()
}

// SHFileOperationW reads pFrom as names each ending in a null, with an extra null closing the list.
fn path_list(paths: &[PathBuf]) -> Vec<u16> {
    paths.iter().flat_map(|p| p.as_os_str().encode_wide().chain([0])).chain([0]).collect()
}

fn present(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

// Removable and network drives have no Recycle Bin, where Windows would delete without asking.
fn recyclable(path: &Path) -> Result<PathBuf, String> {
    let path = shell_path(path)?;
    if path.as_os_str().encode_wide().any(|unit| unit == 0) {
        return Err(format!("{} holds a null character", path.display()));
    }
    let root: Vec<u16> = drive_root(&path).as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: root is a null-terminated UTF-16 string that outlives the call.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
        return Err("This drive has no Recycle Bin".to_string());
    }
    if !present(&path) {
        return Err(format!("The item is missing: {}", path.display()));
    }
    Ok(path)
}

// The shell expects an apartment-threaded COM thread, which a worker of the app's pool is not, so it gets a thread of its own.
fn shell_delete(paths: &[PathBuf]) -> Result<(), String> {
    std::thread::scope(|scope| scope.spawn(|| in_apartment(paths)).join().unwrap_or_else(|_| Err("the Recycle Bin thread panicked".to_string())))
}

fn in_apartment(paths: &[PathBuf]) -> Result<(), String> {
    // SAFETY: balanced by CoUninitialize below when it succeeded, on this same thread.
    let started = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let done = delete_items(paths);
    if started {
        // SAFETY: pairs the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
    done
}

fn delete_items(paths: &[PathBuf]) -> Result<(), String> {
    let list = path_list(paths);
    let mut op = SHFILEOPSTRUCTW { wFunc: FO_DELETE, pFrom: list.as_ptr(), fFlags: FLAGS, ..Default::default() };
    // SAFETY: pFrom points at a double-null-terminated list that outlives the call, and every other pointer is null.
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 {
        return Err(format!("SHFileOperation failed with code 0x{code:X}"));
    }
    if op.fAnyOperationsAborted != 0 {
        return Err("the operation was cancelled".to_string());
    }
    Ok(())
}

pub(crate) fn has_recycle_bin(path: &Path) -> bool {
    let Ok(path) = shell_path(path) else { return false };
    let root: Vec<u16> = drive_root(&path).as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: root is a null-terminated UTF-16 string that outlives the call.
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED }
}

// One shell call for every path that passes the checks; an item still there afterwards is the one that did not go.
pub(crate) fn send_many_to_recycle_bin(paths: &[PathBuf]) -> Vec<Result<(), String>> {
    let checked: Vec<Result<PathBuf, String>> = paths.iter().map(|p| recyclable(p)).collect();
    let ready: Vec<PathBuf> = checked.iter().filter_map(|c| c.as_ref().ok().cloned()).collect();
    let sent = if ready.is_empty() { Ok(()) } else { shell_delete(&ready) };
    checked
        .into_iter()
        .map(|c| match c {
            Err(why) => Err(why),
            Ok(path) if !present(&path) => Ok(()),
            Ok(path) => Err(sent.clone().err().unwrap_or_else(|| format!("{} is still there", path.display()))),
        })
        .collect()
}

pub(crate) fn send_to_recycle_bin(path: &Path) -> Result<(), String> {
    send_many_to_recycle_bin(&[path.to_path_buf()]).swap_remove(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(path: &str) -> String {
        shell_path(Path::new(path)).unwrap().display().to_string()
    }

    #[test]
    fn the_shell_gets_a_path_without_the_verbatim_prefix() {
        assert_eq!(plain(r"\\?\D:\Work\notes.txt"), r"D:\Work\notes.txt");
        assert_eq!(plain(r"\\?\D:\"), r"D:\");
        assert_eq!(plain(r"\\?\UNC\host\share\Work\notes.txt"), r"\\host\share\Work\notes.txt");
        assert_eq!(plain(r"\\host\share\Work\notes.txt"), r"\\host\share\Work\notes.txt");
        assert_eq!(plain(r"D:\Work\notes.txt"), r"D:\Work\notes.txt");
    }

    #[test]
    fn a_name_the_shell_would_rewrite_is_refused() {
        for path in [r"\\?\D:\Work\notes.", r"\\?\D:\Work\notes ", r"\\?\D:\Work\..\notes.txt"] {
            assert!(shell_path(Path::new(path)).is_err(), "{path}");
        }
    }

    #[test]
    fn the_path_list_ends_each_name_and_the_list_with_a_null() {
        let list = path_list(&[PathBuf::from(r"D:\a"), PathBuf::from(r"D:\bc")]);
        let expected: Vec<u16> = "D:\\a\0D:\\bc\0\0".encode_utf16().collect();
        assert_eq!(list, expected);
        assert_eq!(path_list(&[PathBuf::from(r"D:\a")]), "D:\\a\0\0".encode_utf16().collect::<Vec<u16>>());
    }

    #[test]
    fn the_drive_root_keeps_the_prefix_and_its_backslash() {
        assert_eq!(drive_root(Path::new(r"D:\Work\notes.txt")), PathBuf::from(r"D:\"));
        assert_eq!(drive_root(Path::new(r"\\host\share\Work\notes.txt")), PathBuf::from(r"\\host\share\"));
        assert_eq!(drive_root(Path::new(r"Work\notes.txt")), PathBuf::new());
    }
}
