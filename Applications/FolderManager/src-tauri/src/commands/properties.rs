// The Properties window: one native window per item, with the item's facts and a folder's totals computed off the UI thread.
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_yaml::Mapping;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

use super::{locked, off_thread};
use crate::app::storage_session::Storage;
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::resolve;
use crate::platform::volume::cluster_size;
use crate::services::downloads;
use crate::services::properties::{self, Facts, Totals};
use crate::services::tree::{review_links, tree_store};

const PREFIX: &str = "properties-";
const EVENT: &str = "fm://properties-totals";
const TICK: Duration = Duration::from_millis(100);
const SHOW_FALLBACK: Duration = Duration::from_secs(3);
const HOLD: Duration = Duration::from_millis(80);
const GROW: Duration = Duration::from_millis(220);
const STEP: Duration = Duration::from_millis(8);
const WIDTH: f64 = 320.0;
// The page draws its own title bar, so the window holds it above the 430px of content.
const TITLE_BAR: f64 = 32.0;
const FULL_HEIGHT: f64 = TITLE_BAR + 430.0;

// The same item always maps to the same label, so a second request finds the window that is already open.
fn label_of(rel_parts: &[String]) -> String {
    let mut hasher = DefaultHasher::new();
    rel_parts.hash(&mut hasher);
    format!("{PREFIX}{:016x}", hasher.finish())
}

async fn target(app: &AppHandle, rel_parts: Vec<String>) -> R<PathBuf> {
    let app = app.clone();
    off_thread(move || {
        if let Some(path) = super::downloads::system_path(&app, &rel_parts) {
            return path;
        }
        locked(&app.state::<Storage>(), |root| {
            // Only a 998.Review link needs the tree to find its owner.
            let data = if review_links::is_link_path(&rel_parts) { tree_store::load(root)? } else { Mapping::new() };
            match review_links::link_folder(root, &data, &rel_parts)? {
                Some(dir) => Ok(dir),
                None => resolve(root, &rel_parts),
            }
        })
    })
    .await?
}

#[tauri::command]
pub async fn open_properties_window(app: AppHandle, rel_parts: Vec<String>, icon: String, zoom: f64) -> R<()> {
    let fail = |e: tauri::Error| FmError::Internal { message: format!("Could not open the properties window: {e}") };
    let label = label_of(&rel_parts);
    if let Some(open) = app.get_webview_window(&label) {
        open.unminimize().map_err(fail)?;
        return open.set_focus().map_err(fail);
    }
    let name = rel_parts.last().map(|n| n.trim_start_matches(':')).unwrap_or_default();
    let title = format!("{name} Properties");
    let target = serde_json::to_string(&serde_json::json!({ "relParts": rel_parts, "icon": icon })).map_err(|e| FmError::Internal { message: e.to_string() })?;
    let zoom = text_zoom(zoom);
    // Built hidden so it can be centered first, then shown as a bare title bar; a hidden page would not run the animation frames that time the growth.
    // Frameless like the main window: a native frame's invisible resize borders catch the Blur effect as a halo.
    let window = WebviewWindowBuilder::new(&app, label, WebviewUrl::App("index.html".into()))
        .title(title)
        .inner_size(WIDTH * zoom, TITLE_BAR * zoom)
        .visible(false)
        .decorations(false)
        .shadow(false)
        .transparent(true)
        .background_color(tauri::window::Color(0, 0, 0, 0))
        .resizable(false).maximizable(false)
        .theme(Some(tauri::Theme::Dark))
        .additional_browser_args(super::dictionary::BROWSER_ARGS)
        .initialization_script(format!("window.__PROPERTIES__ = {target};"))
        .build()
        .map_err(fail)?;
    center_final_rect(&app, &window, zoom);
    window.show().map_err(fail)?;
    grow_if_stuck(window, zoom);
    Ok(())
}

// The monitor under the cursor, else the one the main window is on.
fn current_monitor(app: &AppHandle) -> Option<tauri::Monitor> {
    let under_cursor = app.cursor_position().ok().and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten());
    under_cursor.or_else(|| app.get_webview_window("main").and_then(|m| m.current_monitor().ok().flatten())).or_else(|| app.primary_monitor().ok().flatten())
}

// The window grows downward from its top edge, so that edge sits where the finished window will be centered in the work area.
fn center_final_rect(app: &AppHandle, window: &tauri::WebviewWindow, zoom: f64) {
    let (Some(monitor), Ok(outer), Ok(inner)) = (current_monitor(app), window.outer_size(), window.inner_size()) else { return };
    let area = monitor.work_area();
    let full = (FULL_HEIGHT * zoom * monitor.scale_factor()).round() as i32 + (outer.height as i32 - inner.height as i32);
    let x = area.position.x + (area.size.width as i32 - outer.width as i32) / 2;
    let y = area.position.y + (area.size.height as i32 - full) / 2;
    if let Err(e) = window.set_position(tauri::PhysicalPosition::new(x, y)) {
        eprintln!("Could not center the properties window: {e}");
    }
}

// The Text size setting zooms the whole page, so the window scales with it to keep the same layout.
pub(super) fn text_zoom(zoom: f64) -> f64 {
    if zoom.is_finite() { zoom.clamp(1.0, 2.0) } else { 1.0 }
}

fn set_height(window: &tauri::WebviewWindow, height: f64, zoom: f64) -> tauri::Result<()> {
    window.set_size(tauri::LogicalSize::new(WIDTH * zoom, height * zoom))
}

// A page that failed before it could grow its window must not leave a title bar behind.
fn grow_if_stuck(window: tauri::WebviewWindow, zoom: f64) {
    std::thread::spawn(move || {
        std::thread::sleep(SHOW_FALLBACK);
        let bar = window.scale_factor().map(|f| (TITLE_BAR * zoom + 1.0) * f).unwrap_or(f64::MAX);
        if !matches!(window.inner_size(), Ok(s) if f64::from(s.height) <= bar) {
            return;
        }
        if let Err(e) = set_height(&window, FULL_HEIGHT, zoom) {
            eprintln!("Could not grow the properties window: {e}");
        }
    });
}

// Called once the labels are painted: the title bar is already up, and the window grows to full height on its own thread so the steps keep their pace; it returns when the growth ends.
#[tauri::command]
pub async fn grow_properties_window(window: tauri::WebviewWindow, animate: bool, zoom: f64) -> R<()> {
    let zoom = text_zoom(zoom);
    off_thread(move || {
        let fail = |e: tauri::Error| FmError::Internal { message: format!("Could not grow the properties window: {e}") };
        if !animate {
            set_height(&window, FULL_HEIGHT, zoom).map_err(fail)?;
            return Ok(());
        }
        std::thread::sleep(HOLD);
        let start = Instant::now();
        loop {
            let t = (start.elapsed().as_secs_f64() / GROW.as_secs_f64()).min(1.0);
            set_height(&window, TITLE_BAR + (FULL_HEIGHT - TITLE_BAR) * (1.0 - (1.0 - t).powi(3)), zoom).map_err(fail)?;
            if t >= 1.0 {
                return Ok(());
            }
            std::thread::sleep(STEP);
        }
    })
    .await?
}

#[tauri::command]
pub async fn item_properties(app: AppHandle, rel_parts: Vec<String>) -> R<Facts> {
    let system_root = rel_parts.len() == 1 && downloads::split_root(&rel_parts).is_some();
    let path = target(&app, rel_parts).await?;
    off_thread(move || properties::facts(&path, system_root, cluster_size(&path))).await?
}

// Totals reach the window as events while the walk runs, so a big folder fills in instead of freezing; a closed window stops the walk.
#[tauri::command]
pub async fn item_totals(app: AppHandle, window: tauri::WebviewWindow, rel_parts: Vec<String>) -> R<Option<Totals>> {
    let path = target(&app, rel_parts).await?;
    let label = window.label().to_string();
    off_thread(move || {
        let mut last = Instant::now();
        properties::walk(&path, cluster_size(&path), &mut |partial| {
            if app.get_webview_window(&label).is_none() {
                return false;
            }
            if last.elapsed() >= TICK {
                last = Instant::now();
                if let Err(e) = app.emit_to(&label, EVENT, partial) {
                    eprintln!("Could not report the properties totals: {e}");
                }
            }
            true
        })
    })
    .await
}
