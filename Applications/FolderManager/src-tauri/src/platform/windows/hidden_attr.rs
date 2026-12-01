// Marks the .ant folder hidden, as a dot-folder is not hidden on Windows, and sets or clears the attribute of a node the app hides.
use std::path::Path;

use super::system::system_command;

// A failed attrib only leaves the folder visible, so it is reported on stderr and the save goes on.
pub(crate) fn hide(dir: &Path) {
    use std::os::windows::process::CommandExt;
    let hidden = system_command("attrib.exe").arg("+h").arg(dir).creation_flags(crate::platform::windows::powershell::CREATE_NO_WINDOW).status();
    match hidden {
        Ok(status) if status.success() => {}
        Ok(status) => eprintln!("Could not hide {}: attrib exited with {status}", dir.display()),
        Err(e) => eprintln!("Could not hide {}: {e}", dir.display()),
    }
}

// Only the hidden bit changes, so read-only, system and the other attributes of the folder stay as they are.
pub(crate) fn set(dir: &Path, on: bool) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};
    // The verbatim form of a canonical path also reaches folders past MAX_PATH.
    let path = std::fs::canonicalize(dir)?;
    let current = std::fs::metadata(&path)?.file_attributes();
    let next = if on { current | FILE_ATTRIBUTE_HIDDEN } else { current & !FILE_ATTRIBUTE_HIDDEN };
    if next == current {
        return Ok(());
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe { SetFileAttributesW(wide.as_ptr(), next) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}
