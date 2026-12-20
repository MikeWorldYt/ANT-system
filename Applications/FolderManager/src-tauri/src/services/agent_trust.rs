// The confirmed MCP actions the user chose to stop being asked about in a storage, kept in its ant.db settings.
use std::path::Path;

use serde_json::json;

use crate::domain::error::R;
use crate::infra::storage::db::Store;
use crate::services::settings_trust;

pub const TRUSTED_KEY: &str = "mcpTrusted";
const MAX_TRUSTED: usize = 64;
const MAX_TITLE: usize = 64;
// Deleting, overwriting a file whole, running installed code and changing settings always ask.
const ALWAYS_ASK: [&str; 6] = ["Delete folder", "Delete file", "Delete downloads", "Write dictionary", "Install extension", "Change setting"];

pub fn can_trust(title: &str) -> bool {
    !ALWAYS_ASK.contains(&title)
}

pub fn valid(value: &str) -> bool {
    serde_json::from_str::<Vec<String>>(value).is_ok_and(|list| list.len() <= MAX_TRUSTED && list.iter().all(|t| can_trust(t) && t.len() <= MAX_TITLE))
}

// An unreadable list, or one not confirmed on this machine, trusts nothing, so it only brings the dialog back.
pub fn trusted(root: &Path) -> R<Vec<String>> {
    let Some(store) = Store::open_existing(root)? else { return Ok(Vec::new()) };
    let mut saved = store.settings()?;
    settings_trust::effective(root, &mut saved);
    Ok(saved.get(TRUSTED_KEY).and_then(|v| serde_json::from_str(v).ok()).unwrap_or_default())
}

pub fn is_trusted(root: &Path, title: &str) -> R<bool> {
    Ok(can_trust(title) && trusted(root)?.iter().any(|t| t == title))
}

pub fn remember(root: &Path, title: &str) -> R<()> {
    let mut list = trusted(root)?;
    if !can_trust(title) || title.len() > MAX_TITLE || list.len() >= MAX_TRUSTED || list.iter().any(|t| t == title) {
        return Ok(());
    }
    list.push(title.to_string());
    Store::open_or_create(root)?.set_setting(TRUSTED_KEY, &json!(list).to_string())?;
    settings_trust::approve(root, &[TRUSTED_KEY])
}
