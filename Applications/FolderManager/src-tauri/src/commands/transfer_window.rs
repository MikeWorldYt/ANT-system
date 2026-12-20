// The transfer window's native side: built hidden, sized by the page for its compact or expanded layout, and kept in the work area's bottom right corner.
use std::time::{Duration, Instant};

use tauri::{AppHandle, Listener, Manager, WebviewUrl, WebviewWindowBuilder};

use super::off_thread;
use crate::domain::error::{FmError, R};
use crate::services::transfer;

const LABEL: &str = "transfer";
const READY_EVENT: &str = "fm://transfer-ready";
const READY_WAIT: Duration = Duration::from_secs(2);
const MARGIN: f64 = 16.0;
const WIDTH: f64 = 420.0;
const MIN_WIDTH: f64 = 360.0;
const MAX_WIDTH: f64 = 560.0;
const COMPACT: f64 = 108.0;
const EXPANDED: f64 = 236.0;
const MIN_HEIGHT: f64 = 96.0;
const GAP: f64 = 8.0;
// On a work area this narrow the chart drops from 72px to 56px.
const NARROW_AREA: f64 = 800.0;
const NARROW_CUT: f64 = 16.0;
const MAX_AREA_SHARE: f64 = 0.5;
const GROW: Duration = Duration::from_millis(180);
const STEP: Duration = Duration::from_millis(8);

// Waits until the new window listens, so it misses no frame; the page shows it once it has sized it. An open window is reused at once.
pub(super) fn open_window(app: &AppHandle) {
    if app.get_webview_window(LABEL).is_some() {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let id = app.once(READY_EVENT, move |_| {
        // The wait may have timed out already; nobody listens then.
        let _ = tx.send(());
    });
    let built = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("Transfer")
        .inner_size(WIDTH, COMPACT)
        .resizable(false)
        .maximizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .background_color(tauri::window::Color(0, 0, 0, 0))
        .always_on_top(true)
        .theme(Some(tauri::Theme::Dark))
        .additional_browser_args(super::dictionary::BROWSER_ARGS)
        .initialization_script("window.__TRANSFER__ = true;")
        .visible(false)
        .build();
    if let Err(e) = built {
        crate::log_error!("Could not open the transfer window: {e}");
    }
    if rx.recv_timeout(READY_WAIT).is_err() {
        app.unlisten(id);
    }
}

fn close_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        if let Err(e) = w.destroy() {
            crate::log_error!("Could not close the transfer window: {e}");
        }
    }
}

// A shown window keeps the screen the user dragged it to; a hidden one opens on the main window's screen.
fn monitor_of(app: &AppHandle, window: &tauri::WebviewWindow, shown: bool) -> Option<tauri::Monitor> {
    let own = if shown { window.current_monitor().ok().flatten() } else { None };
    own.or_else(|| app.get_webview_window("main").and_then(|m| m.current_monitor().ok().flatten())).or_else(|| window.primary_monitor().ok().flatten())
}

// Sizes the window for its stack of compact and expanded cards and its Text size, re-anchored to the bottom right corner at every step so it grows upward; shows it the first time. Returns whether the work area is narrow.
#[tauri::command]
pub async fn fit_transfer_window(app: AppHandle, window: tauri::WebviewWindow, compact: u32, expanded: u32, animate: bool, zoom: f64) -> R<bool> {
    let zoom = super::properties::text_zoom(zoom);
    off_thread(move || {
        let fail = |e: tauri::Error| FmError::Internal { message: format!("Could not fit the transfer window: {e}") };
        let shown = window.is_visible().map_err(fail)?;
        let Some(monitor) = monitor_of(&app, &window, shown) else { return Err(FmError::Internal { message: "No screen to place the transfer window on".to_string() }) };
        let scale = monitor.scale_factor();
        let area = monitor.work_area();
        let (area_w, area_h) = (f64::from(area.size.width) / scale, f64::from(area.size.height) / scale);
        let narrow = area_w <= NARROW_AREA;
        let tall = if narrow { EXPANDED - NARROW_CUT } else { EXPANDED };
        let base = f64::from(compact) * COMPACT + f64::from(expanded) * tall + f64::from((compact + expanded).saturating_sub(1)) * GAP;
        let width = (WIDTH * zoom).clamp(MIN_WIDTH * zoom, MAX_WIDTH * zoom).min(area_w - 2.0 * MARGIN);
        let height = (base * zoom).max(MIN_HEIGHT * zoom).min(area_h * MAX_AREA_SHARE);
        let margin = MARGIN * scale;
        let right = f64::from(area.position.x) + f64::from(area.size.width) - margin;
        let bottom = f64::from(area.position.y) + f64::from(area.size.height) - margin;
        let place = |h: f64| -> tauri::Result<()> {
            let (pw, ph) = ((width * scale).round(), (h * scale).round());
            window.set_size(tauri::PhysicalSize::new(pw as u32, ph as u32))?;
            window.set_position(tauri::PhysicalPosition::new((right - pw) as i32, (bottom - ph) as i32))
        };
        let from = window.inner_size().map(|s| f64::from(s.height) / scale).unwrap_or(height);
        if animate && shown && (from - height).abs() >= 1.0 {
            let start = Instant::now();
            loop {
                let t = (start.elapsed().as_secs_f64() / GROW.as_secs_f64()).min(1.0);
                place(from + (height - from) * (1.0 - (1.0 - t).powi(3))).map_err(fail)?;
                if t >= 1.0 {
                    break;
                }
                std::thread::sleep(STEP);
            }
        } else {
            place(height).map_err(fail)?;
        }
        if !shown {
            window.show().map_err(fail)?;
        }
        Ok(narrow)
    })
    .await?
}

// A job that started meanwhile keeps the window, since its watcher already reuses it.
#[tauri::command]
pub async fn dismiss_transfer_window(app: AppHandle) -> R<()> {
    off_thread(move || {
        if !transfer::running() {
            close_window(&app);
        }
    })
    .await
}
