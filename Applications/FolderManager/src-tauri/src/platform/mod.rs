// OS-specific edges: shell shortcuts, the clipboard, drag out, the Recycle Bin, OS randomness and the Windows tray.
pub mod clipboard;
pub mod drag_out;
pub mod hidden;
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
mod hidden_list;
pub mod random;
pub mod recycle;
pub mod shortcuts;
#[cfg(not(windows))]
mod unix_trash;
pub mod volume;
#[cfg(windows)]
pub mod windows;
