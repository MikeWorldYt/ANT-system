// Facts about the volume that holds a path: its cluster size and whether it is a local disk no sync client watches.
use std::path::Path;

const DEFAULT_CLUSTER: u64 = 4096;
// DRIVE_FIXED from GetDriveTypeW, kept here so no other windows-sys feature is needed.
#[cfg(windows)]
const DRIVE_FIXED: u32 = 3;
// FILE_ATTRIBUTE_PINNED, UNPINNED, RECALL_ON_OPEN and RECALL_ON_DATA_ACCESS: set only on Cloud Files placeholders (OneDrive, Dropbox).
#[cfg(windows)]
const CLOUD_ATTRIBUTES: u32 = 0x0008_0000 | 0x0010_0000 | 0x0004_0000 | 0x0040_0000;
#[cfg(windows)]
const REPARSE_POINT: u32 = 0x400;

// Network shares, removable media and cloud-synced folders all count as not local; an unknown answer does too.
#[cfg(windows)]
pub fn is_local_disk(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumePathNameW};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut root = [0u16; 261];
    // SAFETY: wide is null-terminated, root's length goes with it, and GetDriveTypeW reads the null-terminated root just filled.
    let fixed = unsafe { GetVolumePathNameW(wide.as_ptr(), root.as_mut_ptr(), root.len() as u32) != 0 && GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED };
    fixed && !path.ancestors().any(cloud_synced)
}

// Without a portable drive-type check every volume is treated as one where WAL is unsafe.
#[cfg(not(windows))]
pub fn is_local_disk(_path: &Path) -> bool {
    false
}

// symlink_metadata opens the reparse point itself, so a dehydrated placeholder is not downloaded to answer.
#[cfg(windows)]
fn cloud_synced(dir: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_attributes() & CLOUD_ATTRIBUTES != 0 || (m.file_attributes() & REPARSE_POINT != 0 && cloud_tag(dir)))
}

// IO_REPARSE_TAG_CLOUD and its fifteen numbered variants differ only in bits 12-15.
#[cfg(windows)]
fn cloud_tag(dir: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW};
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: wide is null-terminated and data is a writable WIN32_FIND_DATAW for the call.
    let found = unsafe { FindFirstFileW(wide.as_ptr(), &mut data) };
    if found == INVALID_HANDLE_VALUE {
        return false;
    }
    // SAFETY: found is the valid search handle FindFirstFileW just returned.
    unsafe { FindClose(found) };
    data.dwReserved0 & 0xFFFF_0FFF == 0x9000_001A
}

#[cfg(windows)]
pub fn cluster_size(path: &Path) -> u64 {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceW, GetVolumePathNameW};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut root = [0u16; 261];
    let (mut sectors, mut bytes, mut free, mut total) = (0u32, 0u32, 0u32, 0u32);
    // SAFETY: every pointer is valid for the call and the sizes match the buffers they describe.
    let ok = unsafe { GetVolumePathNameW(wide.as_ptr(), root.as_mut_ptr(), root.len() as u32) != 0 && GetDiskFreeSpaceW(root.as_ptr(), &mut sectors, &mut bytes, &mut free, &mut total) != 0 };
    let size = u64::from(sectors) * u64::from(bytes);
    if ok && size > 0 { size } else { DEFAULT_CLUSTER }
}

#[cfg(not(windows))]
pub fn cluster_size(_path: &Path) -> u64 {
    DEFAULT_CLUSTER
}
