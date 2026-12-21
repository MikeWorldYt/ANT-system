// JSON schemas of the write tools: what each takes, and the short note of what changed that most of them return.
use serde_json::{json, Value};

use super::schema::{nullable, object, output, rel_parts, strings};

const STATUSES: [&str; 4] = ["in-progress", "for-review", "hold", "done"];

fn text(description: &str) -> Value {
    json!({ "type": "string", "minLength": 1, "description": description })
}

fn flag(description: &str) -> Value {
    json!({ "type": "boolean", "description": description })
}

fn status() -> Value {
    json!({ "type": "string", "enum": STATUSES })
}

fn change() -> Value {
    output(
        json!({
            "changed": { "type": "string" },
            "relParts": { "type": ["array", "null"], "items": { "type": "string" }, "description": "Where the changed node is now, when it still exists" },
            "levels": { "type": "array", "items": strings(), "description": "Folders whose children changed; read them again with list_children" },
            "fullTree": { "type": "boolean", "description": "The change reached beyond its folders; read get_tree again" },
            "warnings": strings(),
        }),
        &["changed", "levels", "fullTree", "warnings"],
    )
}

fn on_node(properties: Value, required: &[&str]) -> (Value, Value) {
    let mut properties = properties;
    properties["relParts"] = rel_parts(1);
    let mut all = vec!["relParts"];
    all.extend_from_slice(required);
    (object(properties, &all), change())
}

const NAME: &str = "The editable title only; the app keeps the fixed prefix (id or track number) in front and cleans the title as a rename does";

pub(super) fn add_node() -> (Value, Value) {
    let input = object(json!({ "parent": rel_parts(0), "name": text(NAME) }), &["parent", "name"]);
    (input, change())
}

pub(super) fn add_worknode() -> (Value, Value) {
    let template = text("A folder name in ANT.TEMPLATES whose contents are copied in, on top of the node's Outcomes default template");
    let owner = json!({ "type": "string", "minLength": 1, "maxLength": 100,
        "description": "Who the work is for, as set_owner takes it; several are separated by commas. Left out, it keeps the node's Outcomes default owner, else \"unknown\"" });
    let input = object(json!({ "parent": rel_parts(1), "name": text(NAME), "template": template, "owner": owner }), &["parent", "name"]);
    (input, change())
}

pub(super) fn create_template() -> (Value, Value) {
    let properties = json!({
        "name": text("The template's title; the app cleans it into Train-case and puts the identifier in front"),
        "identifier": { "type": "string", "enum": ["PJ", "PR", "HW", "CR", "TK"], "description": "The worknode tracker the template makes; defaults to the tracker of `from`, and is required without it" },
        "description": text("What the template is for; kept in its own .ant, never copied into worknodes"),
        "from": { "type": "array", "items": { "type": "string" }, "minItems": 2, "description": "relParts of a finished worknode used as reference: its folders and files are copied in, never its .ant" },
    });
    (object(properties, &["name"]), change())
}

pub(super) fn add_support() ->(Value, Value) {
    on_node(json!({ "kind": { "type": "string", "enum": ["REV", "RES", "REC", "SS"], "description": "The support folder to create; the node must be allowed it and not hold one already" } }), &["kind"])
}

pub(super) fn close_worknode() -> (Value, Value) {
    on_node(
        json!({
            "date": text("The delivery date as yy-mm-dd; defaults to today"),
            "all": flag("Deliver everything in the worknode instead of its output"),
            "markDone": flag("Also set the status to done; defaults to true"),
        }),
        &[],
    )
}

pub(super) fn restore_output() -> (Value, Value) {
    on_node(json!({ "status": { "type": "string", "enum": ["in-progress", "for-review", "hold"], "description": "Also reopen the worknode with this status" } }), &[])
}

pub(super) fn set_outcome_default() -> (Value, Value) {
    let key = json!({ "type": "string", "enum": ["output", "status", "owner", "template"] });
    let value = json!({ "type": ["string", "null"], "description": "output: a path like \"render\"; status: a status, or \"none\" for no status; owner: a name; template: a name in ANT.TEMPLATES; null clears it" });
    on_node(json!({ "key": key, "value": value }), &["key", "value"])
}

pub(super) fn add_folder() -> (Value, Value) {
    let input = object(json!({ "parent": rel_parts(1), "path": text("The folder to make, with `/` between levels for nested ones, e.g. \"assets/kit\"") }), &["parent", "path"]);
    (input, change())
}

pub(super) fn move_files() -> (Value, Value) {
    let input = object(
        json!({
            "sources": { "type": "array", "minItems": 1, "items": rel_parts(1), "description": "Each file as relParts; a Downloads file starts with \"::Downloads\"" },
            "destination": rel_parts(1),
        }),
        &["sources", "destination"],
    );
    (input, change())
}

pub(super) fn set_output() -> (Value, Value) {
    on_node(json!({ "output": { "type": ["string", "null"], "description": "Path inside the worknode, e.g. \"render\"; null clears it" } }), &["output"])
}

pub(super) fn rename() -> (Value, Value) {
    on_node(json!({ "name": text(NAME) }), &["name"])
}

pub(super) fn move_folder() -> (Value, Value) {
    let input = object(json!({ "source": rel_parts(1), "destination": rel_parts(1) }), &["source", "destination"]);
    (input, change())
}

pub(super) fn reorder() -> (Value, Value) {
    on_node(json!({ "direction": { "type": "string", "enum": ["up", "down"] } }), &["direction"])
}

pub(super) fn delete() -> (Value, Value) {
    on_node(
        json!({
            "confirmNonEmpty": flag("Required to delete a folder that holds files or folders; without it the call is refused with their count"),
            "expectGhost": flag("True to forget a folder that is missing on disk; it must match what get_node reports as ghost"),
            "discardOutput": flag("Required to delete a done worknode whose output was never delivered; without it the call is refused, deliver with close_worknode first"),
        }),
        &[],
    )
}

pub(super) fn set_type() -> (Value, Value) {
    on_node(json!({ "type": { "type": "string", "enum": ["NODE", "WKB"] }, "status": status() }), &["type"])
}

pub(super) fn set_status() -> (Value, Value) {
    on_node(json!({ "status": status() }), &["status"])
}

pub(super) fn set_owner() -> (Value, Value) {
    on_node(json!({ "owner": { "type": "string", "minLength": 1, "maxLength": 100 } }), &["owner"])
}

pub(super) fn set_tags() -> (Value, Value) {
    on_node(json!({ "tags": { "type": "array", "items": { "type": "string" }, "maxItems": 50, "description": "All the tags the worknode should have, e.g. [\"plans\", \"california\"]; an empty array clears them" } }), &["tags"])
}

pub(super) fn set_flag() -> (Value, Value) {
    on_node(json!({ "on": { "type": "boolean" } }), &["on"])
}

pub(super) fn hide() -> (Value, Value) {
    on_node(json!({ "hidden": { "type": "boolean" }, "recursive": { "type": "boolean", "description": "Default true: also marks the subfolders and files below it hidden to the OS file manager (Hidden attribute on Windows, .hidden lists on Linux), as Explorer's subfolders and files answer does; false marks only the folder itself. The app lists only record the folder." } }), &["hidden"])
}

pub(super) fn set_board() -> (Value, Value) {
    let card = object(
        json!({ "relParts": rel_parts(1), "column": { "type": "string", "enum": ["backlog", "todo", "progress", "done"] }, "order": { "type": "integer", "minimum": 0 } }),
        &["relParts", "column", "order"],
    );
    (object(json!({ "cards": { "type": "array", "items": card, "minItems": 1 } }), &["cards"]), change())
}

pub(super) fn rename_file() -> (Value, Value) {
    on_node(json!({ "name": text("The file's whole new name, extension included") }), &["name"])
}

pub(super) fn delete_file() -> (Value, Value) {
    on_node(json!({}), &[])
}

pub(super) fn preview_project_groups() -> (Value, Value) {
    let group = output(
        json!({
            "name": { "type": "string" }, "files": strings(), "tier": { "type": "string", "enum": ["sure", "likely"] },
            "owner": nullable("string"), "ownerConflict": { "type": "boolean" }, "created": nullable("string"),
        }),
        &["name", "files", "tier"],
    );
    (object(json!({ "folder": rel_parts(1) }), &["folder"]), output(json!({ "groups": { "type": "array", "items": group } }), &["groups"]))
}

pub(super) fn apply_project_groups() -> (Value, Value) {
    let plan = object(
        json!({ "name": { "type": "string", "minLength": 1 }, "files": strings(), "owner": nullable("string"), "created": nullable("string") }),
        &["name", "files"],
    );
    (object(json!({ "folder": rel_parts(1), "plans": { "type": "array", "items": plan, "minItems": 1 } }), &["folder", "plans"]), change())
}

pub(super) fn undo_project_sort() -> (Value, Value) {
    (object(json!({}), &[]), change())
}

pub(super) fn plan_name_migration() -> (Value, Value) {
    let item = output(
        json!({ "path": strings(), "oldName": { "type": "string" }, "newName": { "type": "string" }, "meta": { "type": "object" }, "status": { "type": "object", "description": "kind: Ready, Conflict or Invalid; reason says why when it is not ready" } }),
        &["path", "oldName", "newName", "status"],
    );
    let counts = ["total", "ready", "conflicts", "invalid"].map(|k| (k, json!({ "type": "integer" })));
    let mut properties = json!({ "items": { "type": "array", "items": item } });
    for (k, v) in counts {
        properties[k] = v;
    }
    (object(json!({}), &[]), output(properties, &["total", "ready", "conflicts", "invalid", "items"]))
}

pub(super) fn apply_name_migration() -> (Value, Value) {
    let only = json!({ "type": "array", "items": strings(), "minItems": 1, "description": "Old paths (the `path` of plan items) to migrate; omit to migrate every ready folder" });
    let out = output(json!({ "changed": { "type": "string" }, "report": { "type": "object" }, "warnings": strings() }), &["changed", "report", "warnings"]);
    (object(json!({ "only": only }), &[]), out)
}

pub(super) fn undo_name_migration() -> (Value, Value) {
    (object(json!({}), &[]), output(json!({ "changed": { "type": "string" }, "warnings": strings() }), &["changed", "warnings"]))
}

fn entry() -> Value {
    let words = |description: &str| json!({ "type": "array", "items": { "type": "string", "minLength": 1 }, "description": description });
    object(
        json!({
            "folder": text("The subfolder its files group into, also the entry's heading; \"Do not group\" keeps them in place; a name starting with a node id (\"07.Name\") sends them to that node's review folder"),
            "term": words("Names of the subject; matched as whole words ignoring case and accents, and removed from the file name"),
            "topics": words("Related names, such as characters; matched like terms, kept once in the name and their repeats removed"),
            "only": words("Exact words, case and symbols included; kept in the name"),
            "exclude": words("Words removed from the name of a grouped file; they never decide the group"),
            "ext": words("Extensions such as \".jpg\""),
            "pattern": words("Case-insensitive regular expressions on the name without extension; the match is removed"),
            "prefix": text("Text put at the start of each grouped file's name, unless it already starts with it"),
            "suffix": text("Text put at the end of each grouped file's name, before the extension and any \" (2)\" counter, unless it already ends with it"),
        }),
        &["folder"],
    )
}

pub(super) fn get_dictionary() -> (Value, Value) {
    let list = json!({ "type": "array", "items": entry() });
    let own = json!({ "type": ["array", "null"], "items": entry(), "description": "This folder's own entries; null when it has no dictionary.md" });
    (object(json!({ "relParts": rel_parts(0) }), &["relParts"]), output(json!({ "own": own, "inherited": list }), &["own", "inherited"]))
}

pub(super) fn set_dictionary() -> (Value, Value) {
    let input = object(json!({ "relParts": rel_parts(0), "entries": { "type": "array", "items": entry() } }), &["relParts", "entries"]);
    (input, output(json!({ "changed": { "type": "string" }, "warnings": strings() }), &["changed", "warnings"]))
}
