// Windows file images come from the shell, so icons and thumbnails match Explorer for every file type.
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;
use std::sync::{mpsc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::core::HSTRING;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY};

use super::png_data_url;
use crate::domain::error::{FmError, R};

const THUMBNAIL_PIXELS: i32 = 128;
const ICON_PIXELS: i32 = 16;
// Enough for the side panel width, far below a photo's own size.
const PREVIEW_PIXELS: i32 = 320;

// The grid gets the file's thumbnail, falling back to its type icon; list rows get the small icon only.
pub fn image(path: &Path, large: bool) -> R<Option<String>> {
    let (pixels, flags) = if large { (THUMBNAIL_PIXELS, SIIGBF(0)) } else { (ICON_PIXELS, SIIGBF_ICONONLY) };
    sized(path, pixels, flags)
}

pub fn preview(path: &Path) -> R<Option<String>> {
    sized(path, PREVIEW_PIXELS, SIIGBF(0))
}

// None when Windows has no thumbnail for the file, rather than its type icon.
pub fn thumbnail_only(path: &Path, preview: bool) -> Option<String> {
    sized(path, if preview { PREVIEW_PIXELS } else { THUMBNAIL_PIXELS }, SIIGBF_THUMBNAILONLY).ok().flatten()
}

pub fn type_icon(path: &Path, pixels: u32) -> R<Option<String>> {
    sized(path, pixels as i32, SIIGBF_ICONONLY)
}

pub const fn pixels(preview: bool) -> u32 {
    (if preview { PREVIEW_PIXELS } else { THUMBNAIL_PIXELS }) as u32
}

// Explorer asks for thumbnails in the background; here the call waits, and a shell whose thumbnailer is stuck never answers it.
const THUMBNAIL_WAIT: Duration = Duration::from_secs(3);
// After one stuck thumbnail the rest go straight to type icons for a while, so a stuck shell cannot hold thread after thread.
const PAUSE_AFTER_STUCK: Duration = Duration::from_secs(60);
static STUCK_AT: Mutex<Option<Instant>> = Mutex::new(None);

fn stuck_at() -> MutexGuard<'static, Option<Instant>> {
    STUCK_AT.lock().unwrap_or_else(|e| e.into_inner())
}

// Icon-only images depend on the file type alone, except for these, which carry an icon of their own per file.
const OWN_ICON_TYPES: &[&str] = &["exe", "lnk", "ico", "url", "msi", "cur", "ani", "appref-ms"];
// A storage holds few types, yet odd names can make up many extensions; past this the cache starts over.
const MAX_TYPE_ICONS: usize = 512;
static TYPE_ICONS: Mutex<BTreeMap<(String, i32), String>> = Mutex::new(BTreeMap::new());

fn type_icons() -> MutexGuard<'static, BTreeMap<(String, i32), String>> {
    TYPE_ICONS.lock().unwrap_or_else(|e| e.into_inner())
}

// Folders are left out, as their names can look like extensions and their icons can be custom.
fn type_key(path: &Path, pixels: i32) -> Option<(String, i32)> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    (!ext.is_empty() && !OWN_ICON_TYPES.contains(&ext.as_str()) && path.is_file()).then_some((ext, pixels))
}

// A folder of a thousand files of one type costs the shell a single call.
fn icon(path: &Path, pixels: i32) -> R<Option<String>> {
    let Some(key) = type_key(path, pixels) else { return in_apartment(path, pixels, SIIGBF_ICONONLY) };
    if let Some(url) = type_icons().get(&key) {
        return Ok(Some(url.clone()));
    }
    let url = in_apartment(path, pixels, SIIGBF_ICONONLY)?;
    if let Some(url) = &url {
        let mut icons = type_icons();
        if icons.len() >= MAX_TYPE_ICONS {
            icons.clear();
        }
        icons.insert(key, url.clone());
    }
    Ok(url)
}

// Type icons never hang, so only thumbnails are waited for on a thread of their own; one that does not answer falls back to the icon.
fn sized(path: &Path, pixels: i32, flags: SIIGBF) -> R<Option<String>> {
    if flags == SIIGBF_ICONONLY {
        return icon(path, pixels);
    }
    let paused = stuck_at().is_some_and(|at| at.elapsed() < PAUSE_AFTER_STUCK);
    if !paused {
        let (tx, rx) = mpsc::channel();
        let owned = path.to_path_buf();
        std::thread::spawn(move || {
            // The caller has moved on when this fails; the answer is simply not needed anymore.
            let _ = tx.send(in_apartment(&owned, pixels, flags));
        });
        match rx.recv_timeout(THUMBNAIL_WAIT) {
            Ok(result) => return result,
            Err(_) => {
                crate::log_error!("Windows did not draw the thumbnail of {} within {THUMBNAIL_WAIT:?}; showing type icons for a while", path.display());
                *stuck_at() = Some(Instant::now());
            }
        }
    }
    if flags == SIIGBF_THUMBNAILONLY { Ok(None) } else { icon(path, pixels) }
}

fn in_apartment(path: &Path, pixels: i32, flags: SIIGBF) -> R<Option<String>> {
    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let result = bitmap_url(path, pixels, flags);
    if initialized {
        unsafe { CoUninitialize() };
    }
    result
}

fn bitmap_url(path: &Path, pixels: i32, flags: SIIGBF) -> R<Option<String>> {
    let name = HSTRING::from(path.to_string_lossy().as_ref());
    let factory: IShellItemImageFactory = unsafe { SHCreateItemFromParsingName(&name, None) }
        .map_err(|e| FmError::Internal { message: format!("Windows could not open {}: {e}", path.display()) })?;
    let Ok(bitmap) = (unsafe { factory.GetImage(SIZE { cx: pixels, cy: pixels }, flags) }) else {
        return Ok(None);
    };
    let pixels = read_rgba(bitmap);
    let _ = unsafe { DeleteObject(HGDIOBJ(bitmap.0)) };
    Ok(pixels.map(|(width, height, rgba)| png_data_url(width, height, &rgba)))
}

// Reads the bitmap as top-down BGRA and turns it into RGBA; shell icons without alpha are made opaque.
fn read_rgba(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    let mut info_bitmap = BITMAP::default();
    let copied = unsafe { GetObjectW(HGDIOBJ(bitmap.0), size_of::<BITMAP>() as i32, Some(&mut info_bitmap as *mut BITMAP as *mut c_void)) };
    if copied == 0 || info_bitmap.bmWidth <= 0 || info_bitmap.bmHeight <= 0 {
        return None;
    }
    let (width, height) = (info_bitmap.bmWidth, info_bitmap.bmHeight);
    let mut header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0u8; width as usize * height as usize * 4];
    let hdc = unsafe { CreateCompatibleDC(None) };
    let lines = unsafe { GetDIBits(hdc, bitmap, 0, height as u32, Some(bgra.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS) };
    let _ = unsafe { DeleteDC(hdc) };
    if lines == 0 {
        return None;
    }
    let opaque = bgra.chunks(4).all(|px| px[3] == 0);
    let mut rgba = Vec::with_capacity(bgra.len());
    for px in bgra.chunks(4) {
        rgba.extend_from_slice(&[px[2], px[1], px[0], if opaque { 255 } else { px[3] }]);
    }
    Some((width as u32, height as u32, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_file_has_an_icon_and_a_thumbnail() {
        let dir = crate::test_support::TempDir::new("shell-image");
        let file = dir.path().join("notes.txt");
        std::fs::write(&file, "hello").unwrap();
        for large in [false, true] {
            let url = image(&file, large).unwrap().expect("the shell draws a type icon");
            assert!(url.starts_with("data:image/png;base64,"), "{url}");
        }
    }
}
