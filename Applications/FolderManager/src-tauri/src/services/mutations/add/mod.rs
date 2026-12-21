// A new folder is created with its tree entry, 98 review folder and .ant marker as one journaled step.
#[cfg(test)]
mod tests;

use std::fs;
use std::path::Path;

use serde_yaml::{Mapping, Value};

use super::save::register_ids_at;
use super::{child_rel, ensure_free, finish, guard_frozen, load_synced_at, locate, persist, scope, Mutation};
use crate::domain::names::{editable_part, next_available_id, next_main_category_id, next_track_number, sanitize_train_case, sanitize_upper};
use crate::infra::scan::visible_folders;
use crate::domain::tree_types::{child_entries, META_KEYS};
use crate::services::backup::stamp::local_date;
use crate::domain::config::{NewKind, DATA_DIR, DATA_FLAG, OWNER_KEYS, REVIEW_PREFIX};
use crate::domain::error::{FmError, R};
use crate::domain::support_rules::support_folder_name;
use crate::infra::fs_safe::{io_err, pin_links, resolve, validate_component, Journal, StorageLock};
use crate::infra::naming::free_name;
use crate::services::tree::tree_node::is_reserved;
use crate::services::tree::tree_store;
use crate::infra::storage::db::{folder_key, hide, Store};
use crate::infra::storage::info::{field_of, read_info, write_info};
use crate::services::tree::depth;
use crate::services::tree::tree_store::{get_node, get_node_mut};

// A selected Level 1 node creates a sibling category at the Storage root.
pub fn add_next(root: &Path, rel: &[String], kind: NewKind) -> R<Mutation> {
    add_next_named(root, rel, kind, None)
}

pub fn add_next_named(root: &Path, rel: &[String], kind: NewKind, name: Option<&str>) -> R<Mutation> {
    if rel.is_empty() {
        return Err(FmError::InvalidPath { rel_parts: rel.to_vec(), reason: "the storage root is not a node".to_string() });
    }
    if rel.len() == 1 && kind == NewKind::Worknode {
        return Err(FmError::InvalidPath { rel_parts: rel.to_vec(), reason: "worknodes cannot be created at the storage root".to_string() });
    }
    let parent = if rel.len() == 1 { &[][..] } else { &rel[..rel.len() - 1] };
    add_node_named(root, parent, kind, name)
}

pub fn add_node(root: &Path, parent: &[String], kind: NewKind) -> R<Mutation> {
    add_node_named(root, parent, kind, None)
}

// A given name is cleaned as a rename does and replaces only the editable part; the id or tracker stays the app's.
pub fn add_node_named(root: &Path, parent: &[String], kind: NewKind, name: Option<&str>) -> R<Mutation> {
    let editable = editable_of(name, parent.is_empty())?;
    let _lock = StorageLock::acquire(root)?;
    if !parent.is_empty() && parent.len() >= depth::limit(root)? {
        return add_past_limit(root, parent, kind, editable);
    }
    let (mut data, synced) = load_synced_at(root, parent)?;
    if parent.is_empty() && kind == NewKind::Worknode {
        return Err(FmError::InvalidPath { rel_parts: parent.to_vec(), reason: "worknodes cannot be created at the storage root".to_string() });
    }
    let target = if parent.is_empty() {
        super::Target { abs: root.to_path_buf(), ghost: false, node_type: String::new() }
    } else {
        locate(root, &data, parent)?
    };
    guard_frozen(parent, &target.node_type)?;
    if target.ghost {
        return Err(FmError::GhostNotAllowed { op: "add node".to_string() });
    }
    let limit = depth::limit(root)?;
    let child_depth = parent.len();
    if child_depth >= limit {
        return Err(FmError::DepthLimit);
    }
    let parent_yaml =
        get_node(&data, parent).ok_or_else(|| FmError::NotFound { rel_parts: parent.to_vec() })?;
    // Ghost ids count as taken so a new node never inherits a missing folder's record.
    let mut taken = visible_folders(&target.abs)?;
    taken.extend(child_entries(parent_yaml).map(|(k, _)| k.to_string()));
    let worknode = kind == NewKind::Worknode;
    let named = editable.as_deref();
    let new_name = if parent.is_empty() {
        format!("{:03}.{}", next_main_category_id(&taken), named.unwrap_or("NEW-CATEGORY"))
    } else if worknode {
        let id = super::automations::default_template(root, &target.abs, parent_yaml).map_or("PJ.", |t| super::automations::template_identifier(&t));
        format!("{id}{:03}_{}", next_track_number(id, &taken), named.unwrap_or("New-Worknode"))
    } else {
        format!("{:02}.{}", next_available_id(&taken), named.unwrap_or("New-Node"))
    };
    validate_component(&new_name)?;
    ensure_free(&target.abs, Some(parent_yaml), &new_name, &[])?;

    let new_abs = target.abs.join(&new_name);
    let mut journal = Journal::new();
    journal.mkdir_in(root, &new_abs)?;
    let level = child_depth + 1;
    let mut entry = Mapping::new();
    entry.insert("type".into(), format!("{}-L{level}", if worknode { "WKB" } else { "NODE" }).into());
    if !worknode && level >= 3 {
        entry.insert("flags".into(), DATA_FLAG.into());
    }
    let mut warnings = Vec::new();
    let rev_name = format!("{REVIEW_PREFIX}{}", editable_part(&new_name));
    // A worknode keeps its review shortcuts out of its own folder.
    match if worknode { Ok(()) } else { journal.mkdir_in(root, &new_abs.join(&rev_name)) } {
        // The deepest level keeps its review folder on disk only, as the tree stops at the depth limit.
        Ok(()) if level < limit && !worknode => {
            entry.insert(rev_name.into(), support_entry("REV", level));
        }
        Ok(()) => {}
        Err(e) => warnings.push(format!("Could not create {rev_name}: {e}")),
    }
    // An area starts with its recordings and screenshots folders, as a main category does.
    if level == 2 && level < limit && !worknode {
        for kind in ["REC", "SS"] {
            let Some(name) = support_folder_name(kind, &new_name, level) else { continue };
            match journal.mkdir_in(root, &new_abs.join(&name)) {
                Ok(()) => {
                    entry.insert(name.into(), support_entry(kind, level));
                }
                Err(e) => warnings.push(format!("Could not create {name}: {e}")),
            }
        }
    }
    match get_node_mut(&mut data, parent) {
        Some(node) => {
            node.insert(new_name.clone().into(), entry.into());
        }
        None => {
            let cause = FmError::NotFound { rel_parts: parent.to_vec() };
            return Err(journal.abort("add node", cause));
        }
    }
    persist(root, &data, journal, "add node", &scope(&synced, vec![child_rel(parent, &new_name)]))?;
    // The folder exists now, so a failure here is only reported.
    if let Err(e) = mark_folder(&new_abs, worknode, parent.last().map_or("", String::as_str)) {
        warnings.push(format!("Could not set up {DATA_DIR}: {e}"));
    } else if worknode {
        let defaults = get_node(&data, parent).map_or(Ok(()), |node| super::automations::apply_defaults(root, &target.abs, node, &new_abs));
        if let Err(e) = defaults {
            warnings.push(format!("Could not apply the Outcomes defaults: {e}"));
        }
        if let Err(e) = store_node_meta(root, &child_rel(parent, &new_name), &new_abs) {
            warnings.push(format!("Could not store the node metadata: {e}"));
        }
    }
    let new_rel = child_rel(parent, &new_name);
    let moved = register_ids_at(root, &mut data, std::slice::from_ref(&new_rel), &mut warnings);
    Ok(finish(root, &data, false, Some(new_rel.clone()), warnings, scope(&synced.or_unscoped(moved), vec![new_rel])))
}

fn support_entry(kind: &str, level: usize) -> Value {
    let mut support = Mapping::new();
    support.insert("type".into(), format!("{kind}-L{level}").into());
    support.into()
}

fn editable_of(name: Option<&str>, root_level: bool) -> R<Option<String>> {
    let Some(raw) = name else { return Ok(None) };
    let editable = if root_level { sanitize_upper(raw) } else { sanitize_train_case(raw) };
    if editable.is_empty() {
        return Err(FmError::InvalidName { name: raw.to_string(), reason: "name cannot be empty".to_string() });
    }
    Ok(Some(editable))
}

// Past the depth limit the database tracks nothing, so a node is a plain folder.
fn add_past_limit(root: &Path, parent: &[String], kind: NewKind, editable: Option<String>) -> R<Mutation> {
    if is_reserved(&parent[..1]) {
        return Err(FmError::Reserved { rel_parts: parent.to_vec() });
    }
    if let Some(meta) = parent.iter().find(|p| META_KEYS.contains(&p.as_str())) {
        return Err(FmError::InvalidName { name: meta.clone(), reason: "reserved name".to_string() });
    }
    let data = tree_store::load_paths(root, &[parent.to_vec()])?;
    guard_frozen(parent, &tree_store::get_type(&data, parent))?;
    let dir = resolve(root, parent)?;
    if !dir.is_dir() {
        return Err(FmError::NotFound { rel_parts: parent.to_vec() });
    }
    let worknode = kind == NewKind::Worknode;
    let name = match (worknode, editable) {
        (true, named) => format!("PJ.{:03}_{}", next_track_number("PJ.", &visible_folders(&dir)?), named.as_deref().unwrap_or("New-Worknode")),
        (false, Some(named)) => named,
        (false, None) => free_name(&dir, "New folder", &[])?,
    };
    validate_component(&name)?;
    ensure_free(&dir, None, &name, &[])?;
    let abs = dir.join(&name);
    pin_links(root, &abs).and_then(|_pin| fs::create_dir(&abs).map_err(|e| io_err("create folder", &abs, &e)))?;
    let mut warnings = Vec::new();
    if worknode {
        if let Err(e) = mark_folder(&abs, true, parent.last().map_or("", String::as_str)) {
            warnings.push(format!("Could not set up {DATA_DIR}: {e}"));
        } else if let Err(e) = store_node_meta(root, &child_rel(parent, &name), &abs) {
            warnings.push(format!("Could not store the node metadata: {e}"));
        }
    }
    let new_rel = child_rel(parent, &name);
    Ok(finish(root, &data, false, Some(new_rel.clone()), warnings, vec![new_rel]))
}

// Every created folder gets a .ant folder, which is what lets its id follow it around; worknodes also start their info.json.
pub(super) fn mark_folder(folder: &Path, worknode: bool, parent: &str) -> R<()> {
    if worknode {
        return mark_worknode(folder, parent, "in-progress");
    }
    let dir = folder.join(DATA_DIR);
    fs::create_dir(&dir).map_err(|e| io_err("create info folder", &dir, &e))?;
    hide(&dir);
    Ok(())
}

// ant.db is the source of truth for node metadata, so it takes the values info.json was just given.
fn store_node_meta(root: &Path, rel: &[String], folder: &Path) -> R<()> {
    let info = read_info(folder);
    let value = |keys: &[&str]| info.as_ref().and_then(|i| field_of(i, keys)).map(str::to_string);
    let (created, owner, breadcrumb) = (value(&["created"]), value(&OWNER_KEYS), value(&["breadcrumb"]));
    let changes = [("created", created.as_deref()), ("owner", owner.as_deref()), ("breadcrumb", breadcrumb.as_deref())];
    Store::open_or_create(root)?.set_node_meta(&folder_key(rel), &changes)
}

// Only the keys the info.json lacks get their default, so a worknode's own status and owner stay.
pub(super) fn mark_worknode(folder: &Path, parent: &str, status: &str) -> R<()> {
    let current = read_info(folder);
    let lacks = |keys: &[&str]| current.as_ref().and_then(|info| field_of(info, keys)).is_none();
    let mut updates: Vec<(&[&str], &str, Option<Value>)> = Vec::new();
    if lacks(&["status"]) {
        updates.push((&["status"], "status", Some(status.into())));
    }
    if lacks(&OWNER_KEYS) {
        updates.push((&OWNER_KEYS, "owner", Some("unknown".into())));
    }
    if lacks(&["created"]) {
        updates.push((&["created"], "created", Some(local_date().into())));
    }
    if lacks(&["breadcrumb"]) {
        updates.push((&["breadcrumb"], "breadcrumb", Some(parent.into())));
    }
    if updates.is_empty() {
        return Ok(());
    }
    write_info(folder, &updates)
}
