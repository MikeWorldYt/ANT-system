use super::{drag_plan, native_plan};
use crate::platform::drag_out::ALLOWED_EFFECTS;
use crate::domain::error::FmError;
use crate::test_support::{academic, rel, yaml};

#[test]
fn the_drag_offers_only_move() {
    assert_eq!(ALLOWED_EFFECTS, 2);
    #[cfg(windows)]
    {
        use windows::Win32::System::Ole::DROPEFFECT_MOVE;
        assert_eq!(ALLOWED_EFFECTS, DROPEFFECT_MOVE.0);
    }
}

#[test]
fn an_existing_folder_drags_its_absolute_path() {
    let storage = academic("drag-out-plan");
    let bio = rel(&["100.ACADEMIC", "02.Bio"]);
    let path = drag_plan(storage.path(), &yaml(storage.path()), &bio).unwrap();
    assert_eq!(path, storage.path().join("100.ACADEMIC").join("02.Bio"));
}

#[test]
fn reserved_and_missing_folders_cannot_be_dragged_out() {
    let storage = academic("drag-out-refused");
    let data = yaml(storage.path());
    let reserved = drag_plan(storage.path(), &data, &rel(&["999.Settings"])).unwrap_err();
    assert!(matches!(reserved, FmError::Reserved { .. }), "{reserved:?}");
    let ghost = drag_plan(storage.path(), &data, &rel(&["100.ACADEMIC", "03.Ghost"])).unwrap_err();
    assert!(matches!(ghost, FmError::GhostNotAllowed { .. }), "{ghost:?}");
}

#[test]
fn native_items_drag_out_but_their_folder_does_not() {
    let storage = academic("drag-out-native");
    let base = |_: &str| Ok(storage.path().to_path_buf());
    assert_eq!(native_plan(&rel(&["::Downloads", "100.ACADEMIC"]), base).unwrap(), storage.path().join("100.ACADEMIC"));
    assert!(native_plan(&rel(&["::Downloads"]), base).is_err());
    assert!(native_plan(&rel(&["::Downloads", "missing.png"]), base).is_err());
    assert!(native_plan(&rel(&["::Downloads", ".."]), base).is_err());
}

#[cfg(windows)]
#[test]
fn the_dropfiles_block_lists_wide_paths_after_its_header() {
    use std::path::PathBuf;
    use windows_sys::Win32::UI::Shell::DROPFILES;

    use crate::platform::clipboard::hdrop_bytes;

    let paths = [PathBuf::from(r"C:\a"), PathBuf::from(r"D:\bé")];
    let bytes = hdrop_bytes(&paths);
    let header = size_of::<DROPFILES>();
    assert_eq!(header, 20);
    let field = |i: usize| u32::from_ne_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
    assert_eq!((field(0), field(1), field(2), field(3), field(4)), (header as u32, 0, 0, 0, 1));
    let units: Vec<u16> = bytes[header..].chunks(2).map(|c| u16::from_ne_bytes([c[0], c[1]])).collect();
    let expected: Vec<u16> = r"C:\a".encode_utf16().chain([0]).chain(r"D:\bé".encode_utf16()).chain([0, 0]).collect();
    assert_eq!(units, expected);
}
