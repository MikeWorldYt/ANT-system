// Tries a run's renames on a list of names before any file is touched, so a name already taken refuses the whole run.
use std::collections::HashSet;
use std::path::Path;

use super::plan::PlannedFile;
use crate::domain::config::is_hidden_dir;
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{dir_entries, validate_component};

fn refuse(name: &str, reason: &str) -> FmError {
    FmError::InvalidName { name: name.to_string(), reason: reason.to_string() }
}

// Files filed in a subfolder leave first, then the ones sent elsewhere; the rest come back in an order where each new name is free by its turn.
pub(super) fn run_order<'a>(dir: &Path, rows: &'a [PlannedFile], filed: impl Fn(&PlannedFile) -> bool) -> R<Vec<&'a PlannedFile>> {
    let mut names = HashSet::new();
    for entry in dir_entries(dir, "list folder")? {
        names.insert(entry?.file_name().to_string_lossy().to_lowercase());
    }
    for row in rows {
        validate_component(&row.file)?;
        validate_component(&row.name)?;
        if is_hidden_dir(&row.name) {
            return Err(refuse(&row.name, "reserved name"));
        }
        if !names.contains(&row.file.to_lowercase()) {
            return Err(refuse(&row.file, "the file is no longer in the folder"));
        }
    }
    let taken = |row: &PlannedFile| refuse(&row.name, "another file of the folder has this name");
    for row in rows.iter().filter(|r| r.target.is_none() && filed(r)) {
        names.remove(&row.file.to_lowercase());
    }
    for row in rows.iter().filter(|r| r.target.is_some()) {
        names.remove(&row.file.to_lowercase());
        if names.contains(&row.name.to_lowercase()) {
            return Err(taken(row));
        }
    }
    let mut waiting: Vec<&PlannedFile> = rows.iter().filter(|r| r.target.is_none() && !filed(r) && r.name != r.file).collect();
    let mut order = Vec::with_capacity(waiting.len());
    while !waiting.is_empty() {
        let free = |r: &&PlannedFile| r.name.to_lowercase() == r.file.to_lowercase() || !names.contains(&r.name.to_lowercase());
        let Some(at) = waiting.iter().position(free) else { return Err(taken(waiting[0])) };
        let row = waiting.remove(at);
        names.remove(&row.file.to_lowercase());
        names.insert(row.name.to_lowercase());
        order.push(row);
    }
    Ok(order)
}
