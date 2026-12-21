// The write tools: each runs the mutation and index step its IPC command in `commands/edit.rs` runs, and answers what changed.
use std::path::Path;

use serde::Deserialize;
use serde_json::{json, Value};

use super::protocol::{RpcError, INVALID_PARAMS};
use super::tools::{args, entry, reads, writes};
use super::view::Change;
use super::retry::retrying;
use super::gate::{MAX_BATCH, MAX_ENTRIES, MAX_FILES};
use super::{outcomes, write_schema as schema, Server};
use crate::domain::config::{EditableType, NewKind, WkbStatus, DATA_FLAG};
use crate::domain::error::{FmError, R};
use crate::infra::storage::changes;
use crate::platform::shortcuts::create_shortcuts;
use crate::services::automations::dictionary::{self, Spec};
use crate::services::downloads;
use crate::services::edit;
use crate::services::index::{review_index, ReviewIndexEvent};
use crate::services::migrate_names::plan_legacy_names;
use crate::services::mutations::{self, apply_legacy_names, undo_legacy_names, BoardCard, MoveDirection, Mutation, ProjectPlan};

type Schemas = fn() -> (Value, Value);

#[derive(Clone, Copy)]
enum Kind {
    Read,
    Change,
    Idempotent,
    Destructive,
}

const TOOLS: [(&str, &str, &str, Schemas, Kind); 34] = [
    ("add_node", "Add folder", "Creates a folder inside `parent` (an empty parent adds a root category) with the given name.", schema::add_node, Kind::Change),
    ("add_folder", "Add plain folder", "Creates plain folders inside a worknode, untracked and without an id, e.g. `assets/kit`; anywhere else use add_node.", schema::add_folder, Kind::Change),
    ("add_worknode", "Add worknode", "Creates a worknode inside `parent` with the given name; the app numbers it and fills it from the node's Outcomes defaults. `template` copies another ANT.TEMPLATES folder on top, and `owner` sets its owners as set_owner does. When the user did not say which folder it goes in, call suggest_worknode_parent first and confirm the parent and owner with them.", schema::add_worknode, Kind::Change),
    ("rename", "Rename folder", "Renames a folder: only the editable title changes and the fixed prefix (id or number) is kept; its linked support and review folders follow.", schema::rename, Kind::Change),
    ("move", "Move folder", "Moves a folder into `destination`, where it takes the next free id.", schema::move_folder, Kind::Destructive),
    ("copy", "Copy folder", "Copies a folder into `destination`, keeping its id under the next free \"(n)\" name.", schema::move_folder, Kind::Change),
    ("reorder", "Move up or down", "Swaps a folder's id with its sibling above or below.", schema::reorder, Kind::Destructive),
    ("delete", "Delete folder", "Sends a folder to the Recycle Bin, never deleting it for good; a non-empty folder needs confirmNonEmpty.", schema::delete, Kind::Destructive),
    ("set_type", "Set type", "Makes a folder a NODE or a worknode (WKB), optionally with a worknode status.", schema::set_type, Kind::Idempotent),
    ("set_status", "Set status", "Sets a worknode's status in its info.json; it does not deliver the output, see close_worknode.", schema::set_status, Kind::Idempotent),
    ("set_owner", "Set owner", "Sets a worknode's owners in its info.json; several are separated by commas.", schema::set_owner, Kind::Idempotent),
    ("set_tags", "Set tags", "Replaces a worknode's tags in its info.json; the app lowercases, trims and dedupes them, and an empty list clears them.", schema::set_tags, Kind::Idempotent),
    ("set_favorite", "Set favorite", "Stars or unstars a folder.", schema::set_flag, Kind::Idempotent),
    ("set_important", "Set important", "Marks or unmarks a worknode as important.", schema::set_flag, Kind::Idempotent),
    ("hide", "Hide folder", "Hides or shows a folder below the root level, in the app and for the OS file manager.", schema::hide, Kind::Idempotent),
    ("set_board", "Place board cards", "Places worknodes in task board columns and orders.", schema::set_board, Kind::Idempotent),
    ("move_files", "Move files", "Moves files (or plain folders) into a folder, as a drop in the app: files dropped on a node land in its review folder. Sources may be in the storage or under `::Downloads`, as ui_get_state lists the selection.", schema::move_files, Kind::Destructive),
    ("set_output", "Set output", "Sets the folder or file inside a worknode that is its deliverable (its `output` in info.json), or clears it with null.", schema::set_output, Kind::Idempotent),
    ("rename_file", "Rename file", "Renames a file inside a storage folder.", schema::rename_file, Kind::Change),
    ("delete_file", "Delete file", "Sends a file to the Recycle Bin, never deleting it for good.", schema::delete_file, Kind::Destructive),
    ("preview_project_groups", "Preview project sort", "The projects a review folder's loose files would be sorted into; changes nothing.", schema::preview_project_groups, Kind::Read),
    ("apply_project_groups", "Sort into projects", "Moves a review folder's loose files into new worknodes, as previewed or adjusted.", schema::apply_project_groups, Kind::Destructive),
    ("get_dictionary", "Read dictionary", "A folder's own `.ant/dictionary.md` and the entries in force there, inherited from the folders above; changes nothing.", schema::get_dictionary, Kind::Read),
    ("set_dictionary", "Write dictionary", "Writes a folder's `.ant/dictionary.md` from structured entries, replacing it whole; the app lays out the file and its header. Read ant://guide/dictionary for what each key and heading does, and the current entries with get_dictionary first, then send them all back with the changes.", schema::set_dictionary, Kind::Destructive),
    ("undo_project_sort", "Undo project sort", "Puts the files of the last project sort back and removes the folders it made.", schema::undo_project_sort, Kind::Destructive),
    ("add_support", "Add support folder", "Creates a node's REV, RES, REC or SS folder where its level allows it; one that already exists is refused.", schema::add_support, Kind::Change),
    ("close_worknode", "Close worknode", "Delivers a worknode's output into the Outcomes folder beside it, as finishing it does in the app, and sets it done unless markDone is false. Refused when no output is set: set_output first, or pass `all`.", schema::close_worknode, Kind::Destructive),
    ("restore_output", "Restore output", "Brings a delivered output back into the worknode as a copy and drops its link, optionally reopening the worknode with a status; the Outcomes copy stays.", schema::restore_output, Kind::Change),
    ("set_data_flag", "Set data flag", "Sets or clears the `data` flag that lets a NODE keep files itself; refused where the folder cannot hold files.", schema::set_flag, Kind::Idempotent),
    ("set_outcome_default", "Set Outcomes default", "Sets what each new worknode of a node starts with (output, status, owner or template), kept in its Outcomes folder; null clears it.", schema::set_outcome_default, Kind::Idempotent),
    ("create_template", "Create template", "Creates a template folder in ANT.TEMPLATES, empty or seeded from a finished worknode (`from`: its folders and files are copied, its .ant never); refused if the name is taken. Read ant://guide/worknodes.", schema::create_template, Kind::Change),
    ("plan_name_migration", "Plan name migration", "Lists the folders whose legacy names hold a date, breadcrumb or holder, with the clean name each would get and whether it is ready or in conflict; changes nothing.", schema::plan_name_migration, Kind::Read),
    ("apply_name_migration", "Migrate legacy names", "Renames legacy-named folders to their clean names, moving the extra data to the storage's metadata; `only` limits it to the given old paths. Show plan_name_migration first. Undo with undo_name_migration.", schema::apply_name_migration, Kind::Destructive),
    ("undo_name_migration", "Undo name migration", "Restores the legacy names of the last name migration and removes the metadata it stored.", schema::undo_name_migration, Kind::Destructive),
];

pub(super) fn list() -> Vec<Value> {
    TOOLS
        .iter()
        .map(|(name, title, description, schemas, kind)| {
            let annotations = match kind {
                Kind::Read => reads(title, false),
                _ => writes(title, matches!(kind, Kind::Destructive), matches!(kind, Kind::Idempotent), false),
            };
            entry(name, title, description, schemas(), annotations)
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AddArgs {
    parent: Vec<String>,
    name: String,
    template: Option<String>,
    owner: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NodeArgs {
    rel_parts: Vec<String>,
    name: Option<String>,
    direction: Option<MoveDirection>,
    #[serde(rename = "type")]
    node_type: Option<EditableType>,
    status: Option<WkbStatus>,
    owner: Option<String>,
    on: Option<bool>,
    hidden: Option<bool>,
    recursive: Option<bool>,
    kind: Option<String>,
    #[serde(default)]
    confirm_non_empty: bool,
    #[serde(default)]
    expect_ghost: bool,
    #[serde(default)]
    discard_output: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FolderArgs {
    parent: Vec<String>,
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FilesArgs {
    sources: Vec<Vec<String>>,
    destination: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OutputArgs {
    rel_parts: Vec<String>,
    output: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TagsArgs {
    rel_parts: Vec<String>,
    tags: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveArgs {
    source: Vec<String>,
    destination: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BoardArgs {
    cards: Vec<BoardCard>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupArgs {
    folder: Vec<String>,
    #[serde(default)]
    plans: Option<Vec<ProjectPlan>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MigrateArgs {
    #[serde(default)]
    only: Option<Vec<Vec<String>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DictionaryArgs {
    rel_parts: Vec<String>,
    #[serde(default)]
    entries: Option<Vec<Spec>>,
}

// A missing list would otherwise read as an empty one and wipe or skip everything without a word.
fn required<T>(name: &str, field: &str, value: Option<T>) -> Result<T, RpcError> {
    value.ok_or_else(|| (INVALID_PARAMS, format!("{name}: `{field}` is required")))
}

// The app shows review index progress; here no one listens, and its failures already come back as warnings.
fn quiet(_: &ReviewIndexEvent) -> Result<(), String> {
    Ok(())
}

pub(super) fn indexed(root: &Path, f: impl FnOnce(&Path) -> R<Mutation>) -> R<Mutation> {
    edit::indexed(root, &quiet, f)
}

pub(super) fn search<'a>(f: &'a dyn Fn(&Path) -> R<Mutation>) -> impl Fn(&Path) -> R<Mutation> + 'a {
    move |root| edit::search_indexed(root, f)
}

// A source under `::Downloads` names a file in the user's Downloads folder; any other is a path in the storage.
pub(super) fn source(root: &Path, rel: &[String]) -> R<std::path::PathBuf> {
    match rel.split_first() {
        Some((first, rest)) if first == downloads::ROOT => {
            let path = downloads::path_of(&downloads::system_base()?, rest)?;
            if !path.exists() {
                return Err(crate::domain::error::FmError::NotFound { rel_parts: rel.to_vec() });
            }
            Ok(path)
        }
        _ => mutations::source_path(root, rel),
    }
}

fn refuse_undelivered(server: &Server, rel: &[String]) -> R<()> {
    let root = server.storage()?.root()?;
    if mutations::is_done(&root, rel) && mutations::pending_output(&root, rel)? {
        return Err(FmError::InvalidPath { rel_parts: rel.to_vec(), reason: "it is done but its output was never delivered; deliver it with close_worknode first, or pass `discardOutput` to delete it as it is".to_string() });
    }
    Ok(())
}

pub(super) fn plain(rel: &[String]) -> String {
    rel.join("/")
}

// Names are the user's data: quoted as JSON strings, a name holding quotes or line breaks cannot pass for the server's own words.
pub(super) fn quoted(text: &str) -> String {
    Value::String(text.to_string()).to_string()
}

pub(super) fn path(rel: &[String]) -> String {
    quoted(&plain(rel))
}

fn needs<T>(tool: &str, field: &str, value: Option<T>) -> Result<T, RpcError> {
    value.ok_or_else(|| (INVALID_PARAMS, format!("Invalid arguments for {tool}: missing field `{field}`")))
}

fn limit(tool: &str, what: &str, count: usize, max: usize) -> Result<(), RpcError> {
    if count <= max {
        return Ok(());
    }
    Err((INVALID_PARAMS, format!("Invalid arguments for {tool}: {count} {what} in one call, at most {max}; nothing was changed, send them in smaller calls")))
}

// Destructive tools and any call that touches more than one item wait for the user's yes.
fn asks(name: &str, items: &[String]) -> (&'static str, bool) {
    let tool = TOOLS.iter().find(|t| t.0 == name);
    (tool.map_or("Change", |t| t.1), tool.is_some_and(|t| matches!(t.4, Kind::Destructive)) || items.len() > 1)
}

impl Server {
    // The mutation takes the cross-process lock itself, as in the app; the in-process guard only mirrors `commands::locked`.
    pub(super) fn change(&self, name: &str, items: Vec<String>, changed: String, f: impl Fn(&Path) -> R<Mutation>) -> R<Value> {
        let (title, confirm) = asks(name, &items);
        self.change_as(title, confirm, items, changed, f)
    }

    pub(super) fn change_as(&self, title: &str, confirm: bool, items: Vec<String>, changed: String, f: impl Fn(&Path) -> R<Mutation>) -> R<Value> {
        let storage = self.storage()?;
        let root = storage.root()?;
        self.allow(&root, title, confirm, items)?;
        let _guard = storage.guard();
        let mut change = Change::of(changed, retrying(self.retry, || f(&root))?);
        // Logged after the retries, so a busy log never runs the mutation twice.
        if let Err(e) = changes::record(&root, &change.levels, change.full_tree) {
            change.warnings.push(format!("The open Folder Manager may show this change only after its next refresh: {e}"));
        }
        super::json(change)
    }

    // These services take the cross-process lock themselves and return a report, not a Mutation; the whole tree is logged as changed.
    fn migrating(&self, name: &str, items: Vec<String>, f: impl Fn(&Path) -> R<(Value, bool)>) -> R<Value> {
        let storage = self.storage()?;
        let root = storage.root()?;
        let (title, confirm) = asks(name, &items);
        self.allow(&root, title, confirm, items)?;
        let _guard = storage.guard();
        let (mut out, changed) = retrying(self.retry, || f(&root))?;
        if changed {
            if let Err(e) = changes::record(&root, &[], true) {
                out["warnings"].as_array_mut().map(|w| w.push(json!(format!("The open Folder Manager may show this change only after its next refresh: {e}"))));
            }
        }
        Ok(out)
    }
}

pub(super) fn call(server: &Server, name: &str, arguments: &Value) -> Result<R<Value>, RpcError> {
    Ok(match name {
        "add_node" | "add_worknode" => {
            let a: AddArgs = args(name, arguments)?;
            if name == "add_node" && (a.template.is_some() || a.owner.is_some()) {
                return Err((INVALID_PARAMS, "Invalid arguments for add_node: `template` and `owner` only apply to add_worknode".to_string()));
            }
            let kind = if name == "add_node" { NewKind::Node } else { NewKind::Worknode };
            let what = if name == "add_node" { "folder" } else { "worknode" };
            let owned = a.owner.as_deref().map_or(String::new(), |o| format!(" for {}", quoted(o)));
            server.change(name, Vec::new(), format!("Added a {what} {} in {}{owned}", quoted(&a.name), quoted(&format!("/{}", plain(&a.parent)))), |root| {
                if let Some(template) = &a.template {
                    mutations::check_template(root, template)?;
                }
                indexed(root, |root| {
                    let mut added = mutations::add_node_named(root, &a.parent, kind, Some(&a.name))?;
                    if let (Some(template), Some(rel)) = (&a.template, added.select.clone()) {
                        // The worknode exists by now, so a failed copy is only reported.
                        match mutations::apply_template(root, &rel, template) {
                            Ok(warnings) => added.warnings.extend(warnings),
                            Err(e) => added.warnings.push(format!("Could not apply the template {template}: {e}")),
                        }
                    }
                    // Set after the template and the Outcomes defaults, so the agent's owner wins over a default one.
                    if let (Some(owner), Some(rel)) = (&a.owner, added.select.clone()) {
                        if let Err(e) = mutations::set_details(root, &rel, None, Some(owner)) {
                            added.warnings.push(format!("Could not set the owner: {e}"));
                        }
                    }
                    Ok(added)
                })
            })
        }
        "close_worknode" | "restore_output" | "set_outcome_default" | "create_template" => return outcomes::call(server, name, arguments),
        "add_folder" => {
            let a: FolderArgs = args(name, arguments)?;
            let parts: Vec<String> = a.path.split(['/', '\\']).filter(|p| !p.is_empty()).map(str::to_string).collect();
            server.change(name, Vec::new(), format!("Added the folder {} in {}", quoted(&a.path), path(&a.parent)), |root| mutations::add_folder(root, &a.parent, &parts))
        }
        "move_files" => {
            let a: FilesArgs = args(name, arguments)?;
            limit(name, "files", a.sources.len(), MAX_FILES)?;
            let items = a.sources.iter().map(|s| format!("{} → {}", plain(s), plain(&a.destination))).collect();
            server.change(name, items, format!("Moved {} items into {}", a.sources.len(), path(&a.destination)), |root| {
                let paths = a.sources.iter().map(|rel| source(root, rel)).collect::<R<Vec<_>>>()?;
                server.transferring_into(root, "Moving", &paths, &a.destination, || {
                    indexed(root, |root| {
                        let outcome = mutations::move_in(root, &a.destination, &paths, false, &server.recycle)?;
                        let mut mutation = outcome.mutation;
                        mutation.warnings.extend(outcome.conflicts.iter().map(|c| format!("{} is already in the storage; nothing was placed for it", c.name)));
                        Ok(mutation)
                    })
                })
            })
        }
        "set_output" => {
            let a: OutputArgs = args(name, arguments)?;
            let what = a.output.as_deref().map_or("Cleared the output of".to_string(), |o| format!("Set the output to {} on", quoted(o)));
            server.change(name, vec![plain(&a.rel_parts)], format!("{what} {}", path(&a.rel_parts)), search(&|root| mutations::set_output(root, &a.rel_parts, a.output.as_deref())))
        }
        "set_tags" => {
            let a: TagsArgs = args(name, arguments)?;
            limit(name, "tags", a.tags.len(), MAX_BATCH)?;
            server.change(name, vec![plain(&a.rel_parts)], format!("Set the tags of {}", path(&a.rel_parts)), search(&|root| mutations::set_tags(root, &a.rel_parts, &a.tags)))
        }
        "move" | "copy" => {
            let a: MoveArgs = args(name, arguments)?;
            let copy = name == "copy";
            let verb = if copy { "Copied" } else { "Moved" };
            let items = vec![format!("{} → {}", plain(&a.source), plain(&a.destination))];
            server.change(name, items, format!("{verb} {} into {}", path(&a.source), path(&a.destination)), |root| {
                let from = crate::infra::fs_safe::resolve(root, &a.source)?;
                server.transferring_into(root, if copy { "Copying" } else { "Moving" }, &[from], &a.destination, || {
                    indexed(root, |root| mutations::move_folder(root, &a.source, &a.destination, copy))
                })
            })
        }
        "set_board" => {
            let a: BoardArgs = args(name, arguments)?;
            limit(name, "cards", a.cards.len(), MAX_BATCH)?;
            let items = a.cards.iter().map(|c| plain(&c.rel_parts)).collect();
            server.change(name, items, format!("Placed {} board cards", a.cards.len()), |root| edit::search_indexed(root, |root| mutations::set_board(root, &a.cards)))
        }
        "preview_project_groups" => {
            let a: GroupArgs = args(name, arguments)?;
            server.read(|_, root| Ok(json!({ "groups": mutations::preview_project_groups(root, &a.folder)? })))
        }
        "apply_project_groups" => {
            let a: GroupArgs = args(name, arguments)?;
            let plans = required(name, "plans", a.plans)?;
            limit(name, "plans", plans.len(), MAX_BATCH)?;
            limit(name, "files", plans.iter().map(|p| p.files.len()).sum(), MAX_FILES)?;
            let items = plans.iter().map(|p| format!("{} ({} files)", p.name, p.files.len())).collect();
            server.change(name, items, format!("Sorted {} projects in {}", plans.len(), path(&a.folder)), |root| {
                indexed(root, |root| mutations::apply_project_groups(root, &a.folder, &plans))
            })
        }
        "get_dictionary" => {
            let a: DictionaryArgs = args(name, arguments)?;
            server.read(|_, root| {
                let inherited: Vec<Spec> = (0..=a.rel_parts.len()).filter_map(|end| dictionary::read_specs(root, &a.rel_parts[..end]).transpose()).collect::<R<Vec<_>>>()?.into_iter().flatten().collect();
                Ok(json!({ "own": dictionary::read_specs(root, &a.rel_parts)?, "inherited": inherited }))
            })
        }
        "set_dictionary" => {
            let a: DictionaryArgs = args(name, arguments)?;
            let entries = required(name, "entries", a.entries)?;
            limit(name, "entries", entries.len(), MAX_ENTRIES)?;
            server.storage().and_then(|storage| {
                let root = storage.root()?;
                let (title, confirm) = asks(name, &[]);
                server.allow(&root, title, confirm, vec![format!("{} ({} entries)", plain(&a.rel_parts), entries.len())])?;
                let _guard = storage.guard();
                retrying(server.retry, || dictionary::write(&root, &a.rel_parts, &entries))?;
                let mut warnings = Vec::new();
                if let Err(e) = changes::record(&root, std::slice::from_ref(&a.rel_parts), false) {
                    warnings.push(format!("The open Folder Manager may show this change only after its next refresh: {e}"));
                }
                Ok(json!({ "changed": format!("Wrote the dictionary of {} with {} entries", quoted(&format!("/{}", plain(&a.rel_parts))), entries.len()), "warnings": warnings }))
            })
        }
        "plan_name_migration" => {
            args::<NoArgs>(name, arguments)?;
            server.read(|_, root| plan_legacy_names(root))
        }
        "apply_name_migration" => {
            let a: MigrateArgs = args(name, arguments)?;
            if let Some(only) = &a.only {
                limit(name, "folders", only.len(), MAX_FILES)?;
            }
            let items = a.only.as_ref().map_or(vec!["Every legacy-named folder".to_string()], |o| o.iter().map(|p| plain(p)).collect());
            server.migrating(name, items, |root| {
                let report = apply_legacy_names(root, a.only.as_deref())?;
                let (renamed, skipped, warnings) = (report.renamed, report.skipped, report.warnings.clone());
                Ok((json!({ "changed": format!("Renamed {renamed} folders, skipped {skipped}"), "report": report, "warnings": warnings }), renamed > 0))
            })
        }
        "undo_name_migration" => {
            args::<NoArgs>(name, arguments)?;
            server.migrating(name, vec!["The last name migration".to_string()], |root| {
                let warnings = undo_legacy_names(root)?;
                Ok((json!({ "changed": "Undid the last name migration", "warnings": warnings }), true))
            })
        }
        "undo_project_sort" => {
            args::<NoArgs>(name, arguments)?;
            server.change(name, vec!["The last project sort".to_string()], "Undid the last project sort".to_string(), |root| indexed(root, mutations::undo_project_sort))
        }
        _ => return node_call(server, name, arguments),
    })
}

fn node_call(server: &Server, name: &str, arguments: &Value) -> Result<R<Value>, RpcError> {
    if !TOOLS.iter().any(|t| t.0 == name) {
        return Err((INVALID_PARAMS, format!("Unknown tool: {name}")));
    }
    let a: NodeArgs = args(name, arguments)?;
    let rel = &a.rel_parts;
    let at = path(rel);
    let one = || vec![plain(rel)];
    Ok(match name {
        "rename" => {
            let new = needs(name, "name", a.name.as_deref())?;
            server.change(name, one(), format!("Renamed {at}"), |root| indexed(root, |root| mutations::rename_node(root, rel, new)))
        }
        "reorder" => {
            let dir = needs(name, "direction", a.direction)?;
            server.change(name, one(), format!("Moved {at} {}", if dir == MoveDirection::Up { "up" } else { "down" }), |root| {
                indexed(root, |root| mutations::move_node(root, rel, dir))
            })
        }
        "delete" => {
            let flags = (a.expect_ghost, a.confirm_non_empty);
            // Checked before asking the user, so a refusal never costs them a prompt.
            let checked = if a.discard_output { Ok(()) } else { refuse_undelivered(server, rel) };
            checked.and_then(|()| {
                server.change(name, one(), format!("Sent {at} to the Recycle Bin"), |root| {
                    // A ghost has no folder to measure, so it counts nothing.
                    let target: Vec<_> = crate::infra::fs_safe::resolve(root, rel).ok().into_iter().collect();
                    server.deleting(root, &target, || {
                        edit::delete_node(root, rel, flags, &quiet, create_shortcuts, review_index::rebuild, |p| server.recycle_tracked(p))
                    })
                })
            })
        }
        "add_support" => {
            let kind = needs(name, "kind", a.kind.as_deref())?;
            server.change(name, one(), format!("Added a {kind} folder to {at}"), |root| indexed(root, |root| mutations::add_support(root, rel, kind)))
        }
        "set_data_flag" => {
            let on = needs(name, "on", a.on)?;
            server.change(name, one(), format!("Set data {on} on {at}"), search(&|root| mutations::set_user_flag(root, rel, DATA_FLAG, on)))
        }
        "set_type" => {
            let base = needs(name, "type", a.node_type)?;
            server.change(name, one(), format!("Set the type of {at} to {}", base.as_str()), search(&|root| mutations::set_node_type(root, rel, base, a.status)))
        }
        "set_status" => {
            let status = needs(name, "status", a.status)?;
            server.change(name, one(), format!("Set the status of {at} to {}", status.as_str()), search(&|root| mutations::set_details(root, rel, Some(status), None)))
        }
        "set_owner" => {
            let owner = needs(name, "owner", a.owner.as_deref())?;
            server.change(name, one(), format!("Set the owner of {at}"), search(&|root| mutations::set_details(root, rel, None, Some(owner))))
        }
        "set_favorite" => {
            let on = needs(name, "on", a.on)?;
            server.change(name, one(), format!("Set favorite {on} on {at}"), search(&|root| mutations::set_favorite(root, rel, on)))
        }
        "set_important" => {
            let on = needs(name, "on", a.on)?;
            server.change(name, one(), format!("Set important {on} on {at}"), search(&|root| mutations::set_important(root, rel, on)))
        }
        "hide" => {
            let on = needs(name, "hidden", a.hidden)?;
            let recursive = a.recursive.unwrap_or(true);
            server.change(name, one(), format!("Set hidden {on} on {at}"), search(&|root| mutations::set_hidden(root, rel, on, recursive)))
        }
        "rename_file" => {
            let new = needs(name, "name", a.name.as_deref())?;
            server.change(name, one(), format!("Renamed the file {at}"), |root| mutations::rename_file(root, rel, new))
        }
        "delete_file" => server.change(name, one(), format!("Sent the file {at} to the Recycle Bin"), |root| {
            let target: Vec<_> = mutations::file_path(root, rel).ok().into_iter().collect();
            server.deleting(root, &target, || {
                mutations::delete_file(root, rel, |p| server.recycle_tracked(p))
            })
        }),
        _ => return Err((INVALID_PARAMS, format!("Unknown tool: {name}"))),
    })
}
