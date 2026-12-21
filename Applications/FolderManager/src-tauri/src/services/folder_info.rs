// Reads the read-only `.ant/info.json` that describes a folder, without ever writing or following links out of it.
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{io_err, is_link};

const MAX_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breadcrumb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder: Option<String>,
    #[serde(default)]
    pub extra: BTreeMap<String, String>,
}

fn bad(path: &Path, message: &str) -> FmError {
    FmError::Io { op: "read info".into(), path: path.display().to_string(), message: message.into(), os_code: None }
}

pub fn read_info(folder: &Path) -> R<Option<Info>> {
    let dir = folder.join(".ant");
    let path = dir.join("info.json");
    for p in [&dir, &path] {
        match std::fs::symlink_metadata(p) {
            Ok(meta) if is_link(&meta) => return Err(bad(p, "links are not followed")),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io_err("read info", p, &e)),
        }
    }
    let file = std::fs::File::open(&path).map_err(|e| io_err("read info", &path, &e))?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|e| io_err("read info", &path, &e))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(bad(&path, "file is larger than 64 KiB"));
    }
    serde_json::from_slice(&bytes).map(Some).map_err(|e| bad(&path, &format!("malformed info.json: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn write(dir: &TempDir, body: &[u8]) {
        dir.mkdir(".ant");
        std::fs::write(dir.path().join(".ant/info.json"), body).unwrap();
    }

    #[test]
    fn missing_file_is_none() {
        let dir = TempDir::new("info-none");
        assert_eq!(read_info(dir.path()).unwrap(), None);
        dir.mkdir(".ant");
        assert_eq!(read_info(dir.path()).unwrap(), None);
    }

    #[test]
    fn reads_fields_and_extra() {
        let dir = TempDir::new("info-ok");
        write(&dir, br#"{"version":1,"breadcrumb":"A / B","holder":"Ana","extra":{"k":"v"}}"#);
        let info = read_info(dir.path()).unwrap().unwrap();
        assert_eq!(info.version, 1);
        assert_eq!(info.breadcrumb.as_deref(), Some("A / B"));
        assert_eq!(info.holder.as_deref(), Some("Ana"));
        assert_eq!(info.date, None);
        assert_eq!(info.extra.get("k").map(String::as_str), Some("v"));
    }

    #[test]
    fn minimal_file_defaults_extra() {
        let dir = TempDir::new("info-min");
        write(&dir, br#"{"version":2}"#);
        assert!(read_info(dir.path()).unwrap().unwrap().extra.is_empty());
    }

    #[test]
    fn malformed_is_an_error() {
        let dir = TempDir::new("info-bad");
        write(&dir, b"{not json");
        assert!(matches!(read_info(dir.path()), Err(FmError::Io { .. })));
        write(&dir, br#"{"holder":"no version"}"#);
        assert!(read_info(dir.path()).is_err());
    }

    #[test]
    fn oversized_is_an_error() {
        let dir = TempDir::new("info-big");
        let pad = " ".repeat(MAX_BYTES as usize);
        write(&dir, format!("{{\"version\":1}}{pad}").as_bytes());
        assert!(read_info(dir.path()).is_err());
    }
}
