// Settings that let agents change a storage or steer the updater count only once confirmed on this machine, since ant.db travels with the storage.
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{io_err, write_atomic};
use crate::infra::storage::db::{hash, Store};
use crate::infra::storage::known;
use crate::services::agent_trust::TRUSTED_KEY;
use crate::services::updater::CURRENT_VERSION;
use crate::services::watch::storage_key;

const DIR: &str = "confirmed-settings";
const LEGACY: &str = "legacy.json";
pub const GUARDED: [&str; 5] = ["mcpWrites", TRUSTED_KEY, "autoUpdate", "installUpdates", "betaUpdates"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingSetting {
    pub key: String,
    pub value: String,
}

#[cfg(not(test))]
fn dir() -> R<PathBuf> {
    Ok(crate::services::watch::local_data_dir()?.join(DIR))
}

// Tests never write into the user's own app data.
#[cfg(test)]
fn dir() -> R<PathBuf> {
    Ok(std::env::temp_dir().join(format!("fm-test-data-{}", std::process::id())).join(DIR))
}

// What the app applies when the key is missing, so a value equal to it needs no question.
fn applied_default(key: &str) -> &'static str {
    match key {
        "mcpWrites" => "false",
        TRUSTED_KEY => "[]",
        "betaUpdates" if CURRENT_VERSION.contains('-') => "true",
        "betaUpdates" => "false",
        _ => "true",
    }
}

fn record(dir: &Path, root: &Path) -> PathBuf {
    dir.join(format!("{}.txt", storage_key(root)))
}

fn line(key: &str, value: &str) -> String {
    format!("{key} {}", hash(value))
}

fn read(file: &Path) -> R<Option<String>> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_err("read file", file, &e)),
    }
}

fn write(dir: &Path, file: &Path, lines: &[String]) -> R<()> {
    fs::create_dir_all(dir).map_err(|e| io_err("create folder", dir, &e))?;
    write_atomic(file, lines.iter().map(|l| format!("{l}\n")).collect::<String>().as_bytes())
}

// Taken once, before this version adds a storage to the list, so only storages that older versions opened here keep their values unasked.
fn seed_with(dir: &Path) -> R<()> {
    let file = dir.join(LEGACY);
    if file.is_file() {
        return Ok(());
    }
    let list = dir.parent().map(|d| known::read(&known::file(d))).unwrap_or_default();
    let text = serde_json::to_string(&list).map_err(|e| FmError::Internal { message: e.to_string() })?;
    fs::create_dir_all(dir).map_err(|e| io_err("create folder", dir, &e))?;
    write_atomic(&file, text.as_bytes())
}

pub fn seed() {
    if let Err(e) = dir().and_then(|d| seed_with(&d)) {
        crate::log_error!("Could not note the storages opened before: {e}");
    }
}

// A storage seen for the first time here adopts its values only if an older version had opened it on this machine.
fn confirmed(dir: &Path, root: &Path, saved: &HashMap<String, String>) -> R<Vec<String>> {
    let file = record(dir, root);
    if let Some(text) = read(&file)? {
        return Ok(text.lines().map(str::to_string).collect());
    }
    if let Err(e) = seed_with(dir) {
        crate::log_error!("Could not note the storages opened before: {e}");
        return Ok(Vec::new());
    }
    if !known::listed(&dir.join(LEGACY), root) {
        return Ok(Vec::new());
    }
    let lines: Vec<String> = GUARDED.iter().filter_map(|k| saved.get(*k).map(|v| line(k, v))).collect();
    if let Err(e) = write(dir, &file, &lines) {
        crate::log_error!("Could not keep the confirmed settings of {}: {e}", root.display());
    }
    Ok(lines)
}

fn unconfirmed(dir: &Path, root: &Path, saved: &HashMap<String, String>) -> R<Vec<&'static str>> {
    let lines = confirmed(dir, root, saved)?;
    Ok(GUARDED.into_iter().filter(|k| saved.get(*k).is_some_and(|v| !lines.contains(&line(k, v)))).collect())
}

fn effective_with(dir: &Path, root: &Path, saved: &mut HashMap<String, String>) -> R<()> {
    for key in unconfirmed(dir, root, saved)? {
        saved.remove(key);
    }
    Ok(())
}

fn pending_with(dir: &Path, root: &Path, saved: &HashMap<String, String>) -> R<Vec<PendingSetting>> {
    let keys = unconfirmed(dir, root, saved)?;
    Ok(keys.into_iter().filter_map(|k| saved.get(k).filter(|v| v.as_str() != applied_default(k)).map(|v| PendingSetting { key: k.to_string(), value: v.clone() })).collect())
}

fn approve_with(dir: &Path, root: &Path, keys: &[&str], saved: &HashMap<String, String>) -> R<()> {
    let keys: Vec<&str> = keys.iter().copied().filter(|k| GUARDED.contains(k)).collect();
    if keys.is_empty() {
        return Ok(());
    }
    let mut lines = confirmed(dir, root, saved)?;
    lines.retain(|l| !keys.iter().any(|k| l.starts_with(&format!("{k} "))));
    lines.extend(keys.iter().filter_map(|k| saved.get(*k).map(|v| line(k, v))));
    write(dir, &record(dir, root), &lines)
}

fn follow_with(dir: &Path, old_key: &str, new: &Path) -> R<()> {
    let (from, to) = (dir.join(format!("{old_key}.txt")), record(dir, new));
    if !from.is_file() || to.exists() {
        return Ok(());
    }
    fs::rename(&from, &to).map_err(|e| io_err("move file", &from, &e))
}

// A rename made in this app on this machine keeps its confirmations; a storage renamed or moved outside it is asked about again.
pub fn follow(old_key: &str, new: &Path) {
    if let Err(e) = dir().and_then(|d| follow_with(&d, old_key, new)) {
        crate::log_error!("Could not keep the confirmed settings of {} after its rename: {e}", new.display());
    }
}

fn saved(root: &Path) -> R<HashMap<String, String>> {
    Ok(Store::open_existing(root)?.map(|s| s.settings()).transpose()?.unwrap_or_default())
}

// Drops the values not confirmed here, so the app and the agent gate fall back to the defaults; an unreadable record drops them all.
pub fn effective(root: &Path, saved: &mut HashMap<String, String>) {
    if let Err(e) = dir().and_then(|d| effective_with(&d, root, saved)) {
        crate::log_error!("Could not read the confirmed settings of {}: {e}", root.display());
        for key in GUARDED {
            saved.remove(key);
        }
    }
}

pub fn pending(root: &Path) -> R<Vec<PendingSetting>> {
    pending_with(&dir()?, root, &saved(root)?)
}

// Confirms the values ant.db holds now, as the user just wrote them from this machine.
pub fn approve(root: &Path, keys: &[&str]) -> R<()> {
    approve_with(&dir()?, root, keys, &saved(root)?)
}

// Only values still as the dialog showed them are confirmed, so a change synced in meanwhile is asked about again.
pub fn confirm(root: &Path, shown: &[PendingSetting]) -> R<()> {
    let saved = saved(root)?;
    let keys: Vec<&str> = shown.iter().filter(|p| saved.get(&p.key) == Some(&p.value)).map(|p| p.key.as_str()).collect();
    approve_with(&dir()?, root, &keys, &saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn seeded(name: &str, legacy: &[&Path]) -> TempDir {
        let data = TempDir::new(name);
        data.mkdir(DIR);
        fs::write(data.path().join(DIR).join(LEGACY), serde_json::to_string(legacy).unwrap()).unwrap();
        data
    }

    #[test]
    fn a_storage_from_elsewhere_keeps_its_risky_values_off_until_confirmed() {
        let storage = TempDir::new("trust-foreign");
        let data = seeded("trust-foreign-data", &[]);
        let dir = data.path().join(DIR);
        let saved = map(&[("mcpWrites", "true"), (TRUSTED_KEY, r#"["Move folder"]"#), ("installUpdates", "false"), ("betaUpdates", "true"), ("theme", "light")]);
        let mut shown = saved.clone();
        effective_with(&dir, storage.path(), &mut shown).unwrap();
        assert_eq!(shown, map(&[("theme", "light")]));
        let asked: Vec<String> = pending_with(&dir, storage.path(), &saved).unwrap().into_iter().map(|p| p.key).collect();
        let beta_default = CURRENT_VERSION.contains('-');
        let mut expected = vec!["mcpWrites", TRUSTED_KEY, "installUpdates"];
        if !beta_default {
            expected.push("betaUpdates");
        }
        assert_eq!(asked, expected);
        approve_with(&dir, storage.path(), &["mcpWrites", "theme"], &saved).unwrap();
        let mut shown = saved.clone();
        effective_with(&dir, storage.path(), &mut shown).unwrap();
        assert!(shown.get("mcpWrites").is_some_and(|v| v == "true") && !shown.contains_key(TRUSTED_KEY));
    }

    #[test]
    fn a_confirmation_holds_only_for_the_value_and_the_path_it_was_given() {
        let (a, b) = (TempDir::new("trust-path-a"), TempDir::new("trust-path-b"));
        let data = seeded("trust-path-data", &[]);
        let dir = data.path().join(DIR);
        approve_with(&dir, a.path(), &["mcpWrites"], &map(&[("mcpWrites", "true")])).unwrap();
        let mut copied = map(&[("mcpWrites", "true")]);
        effective_with(&dir, b.path(), &mut copied).unwrap();
        assert!(copied.is_empty(), "the same ant.db under another root is not confirmed");
        let mut changed = map(&[(TRUSTED_KEY, r#"["Move folder"]"#), ("mcpWrites", "true")]);
        effective_with(&dir, a.path(), &mut changed).unwrap();
        assert_eq!(changed, map(&[("mcpWrites", "true")]), "a list that came in later is not confirmed");
    }

    #[test]
    fn a_storage_opened_before_this_version_keeps_its_values_once() {
        let storage = TempDir::new("trust-legacy");
        let data = seeded("trust-legacy-data", &[storage.path()]);
        let dir = data.path().join(DIR);
        let saved = map(&[("mcpWrites", "true"), (TRUSTED_KEY, r#"["Move folder"]"#)]);
        let mut shown = saved.clone();
        effective_with(&dir, storage.path(), &mut shown).unwrap();
        assert_eq!(shown, saved);
        assert!(record(&dir, storage.path()).is_file());
        let mut later = map(&[("mcpWrites", "true"), (TRUSTED_KEY, r#"["Move folder","Move files"]"#)]);
        effective_with(&dir, storage.path(), &mut later).unwrap();
        assert_eq!(later, map(&[("mcpWrites", "true")]), "only the values found at the first look are adopted");
    }

    #[test]
    fn the_first_look_lists_only_the_storages_known_then() {
        let data = TempDir::new("trust-seed");
        let old = Path::new("D:\\Old Storage");
        known::touch(&known::file(data.path()), old).unwrap();
        let dir = data.path().join(DIR);
        seed_with(&dir).unwrap();
        known::touch(&known::file(data.path()), Path::new("E:\\New")).unwrap();
        seed_with(&dir).unwrap();
        assert!(known::listed(&dir.join(LEGACY), old) && !known::listed(&dir.join(LEGACY), Path::new("E:\\New")));
    }

    #[test]
    fn values_equal_to_the_defaults_are_not_asked_about() {
        let storage = TempDir::new("trust-defaults");
        let data = seeded("trust-defaults-data", &[]);
        let saved = map(&[("mcpWrites", "false"), (TRUSTED_KEY, "[]"), ("autoUpdate", "true")]);
        assert!(pending_with(&data.path().join(DIR), storage.path(), &saved).unwrap().is_empty());
    }
}
