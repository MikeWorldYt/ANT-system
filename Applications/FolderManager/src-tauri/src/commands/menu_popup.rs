// The context menu's own borderless window, so a menu can reach past the app's edges like a native one; built hidden once and reused, since a new WebView2 takes a moment to start.
use serde::Serialize;
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::domain::error::{FmError, R};

const LABEL: &str = "menu-popup";
const MAIN: &str = "main";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenRect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuScreen {
    x: i32,
    y: i32,
    area: ScreenRect,
    scale: f64,
}

fn fail(e: tauri::Error) -> FmError {
    FmError::Internal { message: format!("Menu window: {e}") }
}

fn window(app: &AppHandle, label: &str) -> R<WebviewWindow> {
    app.get_webview_window(label).ok_or_else(|| FmError::Internal { message: format!("The {label} window is not open") })
}

// Async on purpose: building a window from a sync command deadlocks on Windows. Owned by main, so it stays above it and minimizes with it.
#[tauri::command]
pub async fn prepare_menu_popup(app: AppHandle) -> R<()> {
    if app.get_webview_window(LABEL).is_some() {
        return Ok(());
    }
    let main = window(&app, MAIN)?;
    let popup = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("index.html".into()))
        .title("Menu")
        .inner_size(1.0, 1.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .background_color(tauri::window::Color(0, 0, 0, 0))
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .focused(false)
        .visible(false)
        .parent(&main)
        .map_err(fail)?
        .additional_browser_args(super::dictionary::BROWSER_ARGS)
        .initialization_script("window.__MENU_POPUP__ = true;")
        .build()
        .map_err(fail)?;
    // Alt+F4 on the menu must not destroy the window every later menu reuses; the page closes the menu itself (onCloseRequested).
    popup.on_window_event(|event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
        }
    });
    // The app quits once its last window is gone, so the hidden menu window must not outlive main.
    main.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
            if let Err(e) = popup.destroy() {
                crate::log_error!("Could not close the menu window: {e}");
            }
        }
    });
    Ok(())
}

// The anchor comes in physical pixels from main's client corner; the work area is that of the monitor under it.
#[tauri::command]
pub async fn menu_popup_screen(app: AppHandle, x: f64, y: f64) -> R<MenuScreen> {
    let main = window(&app, MAIN)?;
    let corner = main.inner_position().map_err(fail)?;
    let (ax, ay) = (corner.x + x.round() as i32, corner.y + y.round() as i32);
    let monitor = app
        .monitor_from_point(f64::from(ax), f64::from(ay))
        .ok()
        .flatten()
        .or_else(|| main.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
        .ok_or_else(|| FmError::Internal { message: "No monitor found for the menu".into() })?;
    let area = monitor.work_area();
    Ok(MenuScreen {
        x: ax,
        y: ay,
        area: ScreenRect { x: area.position.x, y: area.position.y, width: area.size.width, height: area.size.height },
        scale: monitor.scale_factor(),
    })
}

// The size is set again after showing: a window that lands on a monitor with another scale gets resized by the system on the way.
#[tauri::command]
pub async fn place_menu_popup(app: AppHandle, x: i32, y: i32, width: u32, height: u32, show: bool) -> R<()> {
    let popup = window(&app, LABEL)?;
    let size = PhysicalSize::new(width.max(1), height.max(1));
    popup.set_position(PhysicalPosition::new(x, y)).map_err(fail)?;
    popup.set_size(size).map_err(fail)?;
    if show {
        // A closing menu let clicks through; the new one takes them again.
        popup.set_ignore_cursor_events(false).map_err(fail)?;
        popup.show().map_err(fail)?;
        popup.set_size(size).map_err(fail)?;
        popup.set_focus().map_err(fail)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn hide_menu_popup(app: AppHandle) -> R<()> {
    window(&app, LABEL)?.hide().map_err(fail)
}

// While a menu shrinks away, a click goes to what lies under it instead of being lost on the clear window.
#[tauri::command]
pub async fn pass_menu_clicks(app: AppHandle, through: bool) -> R<()> {
    window(&app, LABEL)?.set_ignore_cursor_events(through).map_err(fail)
}

#[tauri::command]
pub async fn focus_main_window(app: AppHandle) -> R<()> {
    window(&app, MAIN)?.set_focus().map_err(fail)
}
