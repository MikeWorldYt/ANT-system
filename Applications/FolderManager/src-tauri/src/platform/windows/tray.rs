// Windows tray: the icon, its menu and the message loop that the icon's hidden window needs.
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::time::Duration;

use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIconBuilder, TrayIconEvent};

use crate::services::watch::host::Watchers;
use crate::services::watch::log;
use crate::services::watch::tray::{path_label, tooltip, OPEN_LABEL, OPEN_STORAGE_LABEL, STOP_ALL_LABEL, STOP_LABEL};

// tauri-build embeds the app icon under this id, so the exe needs no icon file beside it.
const APP_ICON: u16 = 32512;
const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const PM_REMOVE: u32 = 0x0001;
const QS_ALLINPUT: u32 = 0x04FF;
const WM_QUIT: u32 = 0x0012;
const WAIT_FAILED: u32 = 0xFFFF_FFFF;
const WAIT_MS: u32 = 200;

#[repr(C)]
struct Msg {
    hwnd: *mut c_void,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    x: i32,
    y: i32,
}

#[link(name = "user32")]
extern "system" {
    fn PeekMessageW(msg: *mut Msg, hwnd: *mut c_void, min: u32, max: u32, remove: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn MsgWaitForMultipleObjects(count: u32, handles: *const *mut c_void, all: i32, ms: u32, wake: u32) -> u32;
}

type Entry = (PathBuf, MenuId, MenuId);

// The menu is rebuilt whenever a storage joins or leaves, since muda items carry no data to look the root up by.
fn menu(roots: &[PathBuf], open: &MenuItem, stop_all: &MenuItem) -> Result<(Menu, Vec<Entry>), String> {
    let menu = Menu::new();
    let mut entries = Vec::new();
    for root in roots {
        let (open_one, stop_one) = (MenuItem::new(OPEN_STORAGE_LABEL, true, None), MenuItem::new(STOP_LABEL, true, None));
        let sub = Submenu::with_items(path_label(root), true, &[&open_one, &stop_one]).map_err(|e| e.to_string())?;
        menu.append(&sub).map_err(|e| e.to_string())?;
        entries.push((root.clone(), open_one.id().clone(), stop_one.id().clone()));
    }
    menu.append_items(&[&PredefinedMenuItem::separator(), open, stop_all]).map_err(|e| e.to_string())?;
    Ok((menu, entries))
}

pub fn run(watchers: &mut Watchers) -> Result<(), String> {
    let open = MenuItem::new(OPEN_LABEL, true, None);
    let stop_all = MenuItem::new(STOP_ALL_LABEL, true, None);
    let roots = watchers.roots();
    let (first, mut entries) = menu(&roots, &open, &stop_all)?;
    let icon = Icon::from_resource(APP_ICON, None).map_err(|e| e.to_string())?;
    // Hover and click events are unused; a no-op handler keeps them from queueing all session long.
    TrayIconEvent::set_event_handler(Some(|_: TrayIconEvent| {}));
    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip(tooltip(&roots))
        .with_menu(Box::new(first))
        .build()
        .map_err(|e| e.to_string())?;
    while !watchers.is_empty() {
        if !pump() {
            watchers.stop_all();
        }
        let mut changed = watchers.poll();
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == *open.id() {
                open_gui(None);
            } else if event.id == *stop_all.id() {
                log("info", "Watch: all stopped from the tray");
                watchers.stop_all();
                changed = true;
            } else if let Some((root, ..)) = entries.iter().find(|(_, o, _)| *o == event.id) {
                open_gui(Some(root.as_path()));
            } else if let Some((root, ..)) = entries.iter().find(|(.., s)| *s == event.id) {
                watchers.stop(root);
                changed = true;
            }
        }
        let roots = watchers.roots();
        if changed && !roots.is_empty() {
            let (next, next_entries) = menu(&roots, &open, &stop_all)?;
            tray.set_menu(Some(Box::new(next)));
            tray.set_tooltip(Some(tooltip(&roots))).map_err(|e| e.to_string())?;
            entries = next_entries;
        }
    }
    Ok(())
}

// Returns false once the thread received WM_QUIT.
fn pump() -> bool {
    let mut msg = Msg { hwnd: null_mut(), message: 0, wparam: 0, lparam: 0, time: 0, x: 0, y: 0 };
    // SAFETY: plain user32 calls on this thread's own queue with a valid, owned MSG buffer.
    unsafe {
        if MsgWaitForMultipleObjects(0, null(), 0, WAIT_MS, QS_ALLINPUT) == WAIT_FAILED {
            std::thread::sleep(Duration::from_millis(WAIT_MS.into()));
        }
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            if msg.message == WM_QUIT {
                return false;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    true
}

// The same exe with other arguments, detached so ending this process never ends the child.
fn spawn_self<I, A>(args: I) -> std::io::Result<()>
where
    I: IntoIterator<Item = A>,
    A: AsRef<std::ffi::OsStr>,
{
    Command::new(std::env::current_exe()?)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .map(|_| ())
}

// A second watcher on a root that already has one fails the guard and exits, so calling this twice is harmless.
pub fn start_headless(flag: &str, root: &Path) -> std::io::Result<()> {
    spawn_self([flag.as_ref(), root.as_os_str()])
}

// The GUI is the same exe started without `--watch`, opening the given storage.
fn open_gui(root: Option<&Path>) {
    match spawn_self(root) {
        Ok(()) => log("info", "Watch: opened FolderManager from the tray"),
        Err(e) => log("error", &format!("Watch: could not open FolderManager: {e}")),
    }
}
