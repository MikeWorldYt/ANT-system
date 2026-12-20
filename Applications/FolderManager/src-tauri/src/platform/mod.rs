// OS-specific edges: shell shortcuts, the clipboard, drag out, the Recycle Bin, OS randomness, scheduled tasks and the Windows tray.
pub mod clipboard;
pub mod drag_out;
pub mod hidden;
pub(crate) mod process;
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
mod hidden_list;
pub mod random;
pub mod recycle;
#[cfg(any(test, not(windows)))]
pub mod schedule;
pub mod shortcuts;
#[cfg(not(windows))]
mod unix_trash;
pub mod volume;
#[cfg(windows)]
pub mod windows;
