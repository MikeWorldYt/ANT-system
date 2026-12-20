// An Outcomes folder keeps the defaults its node gives every new worknode; a review folder keeps which of its automations run on their own.
use std::fs;
use std::path::Path;

use serde::Serialize;
use serde_yaml::{Mapping, Value};

use super::{child_rel, editable_target, finish, locate, scope, load_synced_at, parent_of, LevelPatch, Mutation};
use crate::domain::config::{is_hidden_dir, AUTO_ADD_DATE_FLAG, AUTO_GROUP_FLAG, AUTO_REDUCE_FLAG, AUTO_REMOVE_DATE_FLAG, AUTO_REMOVE_SYMBOLS_FLAG, AUTO_SORT_FLAG, FOOTPRINT_FILENAME, OWNER_KEYS, TEMPLATES_ROOT, WKB_IDENTIFIERS, DATA_DIR};
use crate::domain::error::{FmError, R};
use crate::domain::names::sanitize_train_case;
use crate::domain::tree_types::{child_entries, flags_in, runs_automations, type_base};
use crate::infra::fs_safe::{io_err, pin_links, redirects, resolve, validate_component, StorageLock};
use crate::infra::footprint_file::mirror_flags;
use crate::infra::storage::info::{field_of, read_info, write_info, NodeInfo};
use crate::services::tree::tree_store::{self, get_node, get_node_mut, set_flag};
use crate::services::tree::tree_node::{is_reserved, parse_status};

pub const DEFAULT_OUTPUT: &str = "defaultOutput";
pub const DEFAULT_STATUS: &str = "defaultStatus";
pub const DEFAULT_OWNER: &str = "defaultOwner";
pub const DEFAULT_TEMPLATE: &str = "defaultTemplate";
// Stored for an explicitly empty status, so it differs from the unset in-progress default.
const NO_STATUS: &str = "none";

pub fn set_default(root: &Path, rel: &[String], key: &str, value: Option<&str>) -> R<Mutation> {
    let _lock = StorageLock::acquire(root)?;
    let (data, synced) = load_synced_at(root, parent_of(rel))?;
    let target = editable_target(root, &data, rel, "edit")?;
    if type_base(&target.node_type) != "OUT" {
        return Err(FmError::InvalidPath { rel_parts: rel.to_vec(), reason: "only an Outcomes folder has automations".to_string() });
    }
    let value = value.map(str::trim).filter(|v| !v.is_empty());
    let normalized;
    let value = if key == DEFAULT_OUTPUT {
        normalized = match value.map(output_parts) {
            Some(None) => return Err(FmError::InvalidPath { rel_parts: rel.to_vec(), reason: "the output must be a path inside the worknode".to_string() }),
            Some(Some(parts)) if !parts.is_empty() => Some(format!("/{}", parts.join("/"))),
            _ => None,
        };
        normalized.as_deref()
    } else {
        value
    };
    match key {
        DEFAULT_STATUS => {
            if value.is_some_and(|v| v != NO_STATUS && parse_status(v).is_none()) {
                return Err(FmError::InvalidPath { rel_parts: rel.to_vec(), reason: "unknown status".to_string() });
            }
        }
        DEFAULT_OWNER | DEFAULT_OUTPUT => {}
        DEFAULT_TEMPLATE => {
            if let Some(name) = value {
                validate_component(name)?;
                if !root.join(TEMPLATES_ROOT).join(name).is_dir() {
                    return Err(FmError::InvalidPath { rel_parts: rel.to_vec(), reason: format!("no template named {name} in {TEMPLATES_ROOT}") });
                }
            }
        }
        _ => return Err(FmError::Internal { message: format!("unknown automation {key}") }),
    }
    write_info(&target.abs, &[(&[key][..], key, value.map(Value::from))])?;
    Ok(finish(root, &data, false, Some(rel.to_vec()), Vec::new(), scope(&synced, vec![rel.to_vec()])))
}

// The parts of an output path with either slash and any leading or trailing ones dropped; None when a part could leave the worknode.
fn output_parts(raw: &str) -> Option<Vec<String>> {
    let parts: Vec<String> = raw.replace('\\', "/").split('/').map(str::trim).filter(|p| !p.is_empty()).map(str::to_string).collect();
    parts.iter().all(|p| validate_component(p).is_ok() && !is_hidden_dir(p)).then_some(parts)
}

// What the Properties window shows: the Outcomes folder the defaults live in, with each saved value as written ("" when unset).
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeDefaults {
    pub outcomes: Vec<String>,
    pub output: String,
    pub status: String,
    pub owner: String,
    pub template: String,
}

// A node maps to its own Outcomes child, and an Outcomes folder to itself; anything else has no defaults to set.
pub fn outcome_defaults(root: &Path, rel: &[String]) -> R<Option<OutcomeDefaults>> {
    if rel.is_empty() || is_reserved(rel) {
        return Ok(None);
    }
    let (data, _) = load_synced_at(root, rel)?;
    let target = locate(root, &data, rel)?;
    if target.ghost {
        return Ok(None);
    }
    let outcomes = if type_base(&target.node_type) == "OUT" {
        rel.to_vec()
    } else {
        let Some(node) = get_node(&data, rel) else { return Ok(None) };
        let Some((name, _)) = child_entries(node).find(|(_, c)| type_base(c.get("type").and_then(Value::as_str).unwrap_or("")) == "OUT") else { return Ok(None) };
        child_rel(rel, name)
    };
    let folder = locate(root, &data, &outcomes)?;
    if folder.ghost {
        return Ok(None);
    }
    let info = read_info(&folder.abs);
    let saved = |key: &str| info.as_ref().and_then(|i| info_field(i, key)).unwrap_or_default();
    Ok(Some(OutcomeDefaults { outcomes, output: saved(DEFAULT_OUTPUT), status: saved(DEFAULT_STATUS), owner: saved(DEFAULT_OWNER), template: saved(DEFAULT_TEMPLATE) }))
}

pub fn set_review_automation(root: &Path, rel: &[String], automation: &str, on: bool) -> R<Mutation> {
    let flag = match automation {
        "reduce" => AUTO_REDUCE_FLAG,
        "sort" => AUTO_SORT_FLAG,
        "group" => AUTO_GROUP_FLAG,
        "addDate" => AUTO_ADD_DATE_FLAG,
        "removeDate" => AUTO_REMOVE_DATE_FLAG,
        "removeSymbols" => AUTO_REMOVE_SYMBOLS_FLAG,
        _ => return Err(FmError::Internal { message: format!("unknown automation {automation}") }),
    };
    let _lock = StorageLock::acquire(root)?;
    let (mut data, synced) = load_synced_at(root, parent_of(rel))?;
    let target = locate(root, &data, rel)?;
    let node = get_node_mut(&mut data, rel).ok_or_else(|| FmError::NotFound { rel_parts: rel.to_vec() })?;
    if target.ghost || !runs_automations(type_base(&target.node_type), &flags_in(node)) {
        return Err(FmError::InvalidPath { rel_parts: rel.to_vec(), reason: "this folder has no automations; activate them first".to_string() });
    }
    set_flag(node, flag, on);
    let flags = flags_in(node);
    tree_store::save(root, &data)?;
    // The tree already holds the flag, so a failed mirror into dragpath.json is only reported.
    let warnings = mirror_flags(&target.abs, &flags).err().map(|e| format!("Could not update {FOOTPRINT_FILENAME}: {e}")).into_iter().collect();
    Ok(finish(root, &data, false, Some(rel.to_vec()), warnings, scope(&synced, vec![rel.to_vec()])))
}

fn outcomes_info(parent_dir: &Path, parent_yaml: &Mapping) -> Option<NodeInfo> {
    let (name, _) = child_entries(parent_yaml).find(|(_, c)| type_base(c.get("type").and_then(Value::as_str).unwrap_or("")) == "OUT")?;
    read_info(&parent_dir.join(name))
}

fn info_field(info: &NodeInfo, key: &str) -> Option<String> {
    field_of(info, &[key]).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string)
}

// The template the node's Outcomes picked, while its folder is still there.
pub(super) fn default_template(root: &Path, parent_dir: &Path, parent_yaml: &Mapping) -> Option<String> {
    let name = info_field(&outcomes_info(parent_dir, parent_yaml)?, DEFAULT_TEMPLATE)?;
    root.join(TEMPLATES_ROOT).join(&name).is_dir().then_some(name)
}

// "PR.Video-Short" makes PR worknodes; a template without a known identifier keeps the PJ default.
pub(super) fn template_identifier(template: &str) -> &'static str {
    WKB_IDENTIFIERS.iter().find(|id| template.get(..id.len()).is_some_and(|head| head.eq_ignore_ascii_case(id))).copied().unwrap_or("PJ.")
}

// A template is an unnumbered folder of ANT.TEMPLATES named by its identifier and title; its description stays in its own .ant, which is never copied.
// `from` is a finished worknode whose folders and files seed the template and whose tracker is the default identifier.
pub fn create_template(root: &Path, identifier: Option<&str>, name: &str, description: Option<&str>, from: Option<&[String]>) -> R<Vec<String>> {
    let source = from.map(|rel| {
        let tracker = rel.last().and_then(|n| WKB_IDENTIFIERS.iter().find(|t| n.starts_with(*t))).ok_or_else(|| FmError::InvalidPath { rel_parts: rel.to_vec(), reason: "the reference must be a worknode".to_string() })?;
        let abs = resolve(root, rel)?;
        if !abs.is_dir() {
            return Err(FmError::NotFound { rel_parts: rel.to_vec() });
        }
        Ok((*tracker, abs))
    }).transpose()?;
    let identifier = identifier.or(source.as_ref().map(|(tracker, _)| *tracker)).ok_or_else(|| FmError::InvalidName { name: String::new(), reason: "give an identifier or a reference worknode".to_string() })?;
    let id = WKB_IDENTIFIERS.iter().find(|i| i.trim_end_matches('.').eq_ignore_ascii_case(identifier.trim_end_matches('.'))).ok_or_else(|| FmError::InvalidName { name: identifier.to_string(), reason: "unknown worknode identifier".to_string() })?;
    let title = sanitize_train_case(name);
    if title.is_empty() {
        return Err(FmError::InvalidName { name: name.to_string(), reason: "name cannot be empty".to_string() });
    }
    let folder = format!("{id}{title}");
    validate_component(&folder)?;
    let _lock = StorageLock::acquire(root)?;
    let home = root.join(TEMPLATES_ROOT);
    pin_links(root, &home).and_then(|_pin| fs::create_dir_all(&home).map_err(|e| io_err("create folder", &home, &e)))?;
    let dir = home.join(&folder);
    if dir.exists() {
        return Err(FmError::AlreadyExists { name: folder });
    }
    let _pin = pin_links(root, &dir)?;
    fs::create_dir(&dir).map_err(|e| io_err("create folder", &dir, &e))?;
    if let Some((_, abs)) = &source {
        if let Err(e) = pin_links(root, abs).and_then(|_from| copy_into(abs, &dir)) {
            if let Err(cleanup) = fs::remove_dir_all(&dir) {
                crate::log_error!("Could not remove the partial template {}: {cleanup}", dir.display());
            }
            return Err(e);
        }
    }
    if let Some(text) = description.map(str::trim).filter(|t| !t.is_empty()) {
        write_info(&dir, &[(&["description"][..], "description", Some(text.into()))])?;
    }
    Ok(vec![TEMPLATES_ROOT.to_string(), folder])
}

// The template as a Mutation for callers that report the level to read again; it has no tree node to patch.
pub fn make_template(root: &Path, identifier: Option<&str>, name: &str, description: Option<&str>, from: Option<&[String]>) -> R<Mutation> {
    let select = create_template(root, identifier, name, description, from)?;
    let levels = vec![LevelPatch { parent: vec![TEMPLATES_ROOT.to_string()], has_children: true, children: Vec::new() }];
    Ok(Mutation { tree: None, levels, select: Some(select), warnings: Vec::new(), touched: Vec::new(), before: Vec::new() })
}

// What the worknode already has, its .ant marker above all, is never overwritten; links in the template are skipped, never followed out of it.
fn copy_into(from: &Path, to: &Path) -> R<()> {
    for entry in fs::read_dir(from).map_err(|e| io_err("read template", from, &e))? {
        let entry = entry.map_err(|e| io_err("read template", from, &e))?;
        let name = entry.file_name();
        let (src, dst) = (entry.path(), to.join(&name));
        if name == DATA_DIR || dst.exists() {
            continue;
        }
        let meta = fs::symlink_metadata(&src).map_err(|e| io_err("read template", &src, &e))?;
        if redirects(&src, &meta)? {
            continue;
        }
        if meta.is_dir() {
            fs::create_dir(&dst).map_err(|e| io_err("copy template", &dst, &e))?;
            copy_into(&src, &dst)?;
        } else {
            fs::copy(&src, &dst).map_err(|e| io_err("copy template", &dst, &e))?;
        }
    }
    Ok(())
}

pub fn check_template(root: &Path, name: &str) -> R<()> {
    validate_component(name)?;
    if !root.join(TEMPLATES_ROOT).join(name).is_dir() {
        return Err(FmError::InvalidName { name: name.to_string(), reason: format!("no template named {name} in {TEMPLATES_ROOT}") });
    }
    Ok(())
}

// A chosen template lands on top of the Outcomes default's files; the worknode keeps the number its default gave it, so a different identifier is warned.
pub fn apply_template(root: &Path, rel: &[String], template: &str) -> R<Vec<String>> {
    copy_into(&root.join(TEMPLATES_ROOT).join(template), &resolve(root, rel)?)?;
    let id = template_identifier(template);
    Ok(rel.last().filter(|name| !name.starts_with(id)).map(|name| format!("{name} keeps its own identifier; the template {template} is a {id} one")).into_iter().collect())
}

// Fills a new worknode from its node's Outcomes defaults; an unset status keeps the in-progress it was created with.
pub(super) fn apply_defaults(root: &Path, parent_dir: &Path, parent_yaml: &Mapping, worknode: &Path) -> R<()> {
    if let Some(template) = default_template(root, parent_dir, parent_yaml) {
        copy_into(&root.join(TEMPLATES_ROOT).join(template), worknode)?;
    }
    let Some(info) = outcomes_info(parent_dir, parent_yaml) else { return Ok(()) };
    let field = |key: &str| info_field(&info, key);
    let mut updates: Vec<(&[&str], &str, Option<Value>)> = Vec::new();
    match field(DEFAULT_STATUS).as_deref() {
        Some(NO_STATUS) => updates.push((&["status"], "status", None)),
        Some(status) => updates.push((&["status"], "status", Some(status.into()))),
        None => {}
    }
    if let Some(owner) = field(DEFAULT_OWNER) {
        updates.push((&OWNER_KEYS, "owner", Some(owner.into())));
    }
    // Both the old `render` and the `/render` form read the same.
    if let Some(mut parts) = field(DEFAULT_OUTPUT).and_then(|o| output_parts(&o)).filter(|p| !p.is_empty()) {
        updates.push((&["output"], "output", Some(parts.join("/").into())));
        // A last part with an extension names the deliverable file, which is never created; only the folders above it are.
        if parts.last().is_some_and(|last| Path::new(last).extension().is_some()) {
            parts.pop();
        }
        if !parts.is_empty() {
            let dir = resolve(worknode, &parts)?;
            pin_links(root, &dir).and_then(|_pin| fs::create_dir_all(&dir).map_err(|e| io_err("create output folder", &dir, &e)))?;
        }
    }
    if updates.is_empty() {
        return Ok(());
    }
    write_info(worknode, &updates)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::test_support::{rel, storage, TempDir};

    #[test]
    fn a_link_inside_a_template_is_never_followed() {
        let dir = storage("template-link", &["100.WORK/PJ.001_A", "ANT.TEMPLATES/PJ.Base/Footage"], "100.WORK:\n  type: NODE-L1\n  PJ.001_A: {type: WKB-L2}\n");
        let outside = TempDir::new("template-link-outside");
        fs::write(outside.path().join("secret.txt"), "x").unwrap();
        let template = dir.path().join(TEMPLATES_ROOT).join("PJ.Base");
        fs::write(template.join("Footage").join("clip.txt"), "raw").unwrap();
        if !crate::test_support::junction(&template.join("linked"), outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        apply_template(dir.path(), &rel(&["100.WORK", "PJ.001_A"]), "PJ.Base").unwrap();
        let worknode = dir.path().join("100.WORK").join("PJ.001_A");
        assert_eq!(fs::read_to_string(worknode.join("Footage").join("clip.txt")).unwrap(), "raw");
        assert!(!worknode.join("linked").exists());
        fs::remove_dir(template.join("linked")).unwrap();
    }

    #[test]
    fn a_templates_folder_turned_into_a_junction_gets_no_template() {
        let dir = TempDir::new("template-home-link");
        let outside = TempDir::new("template-home-link-outside");
        let home = dir.path().join(TEMPLATES_ROOT);
        if !crate::test_support::junction(&home, outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        let err = create_template(dir.path(), Some("PJ."), "Base", None, None).unwrap_err();
        assert!(matches!(err, FmError::InvalidPath { .. }), "{err:?}");
        assert!(crate::test_support::names(outside.path()).is_empty());
        fs::remove_dir(&home).unwrap();
    }
}
