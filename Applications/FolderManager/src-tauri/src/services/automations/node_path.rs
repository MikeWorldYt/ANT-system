// Resolves `@/` headings: each segment by full name, title or `*` wildcard, and a missing last one becomes a folder the run creates.
use std::collections::HashMap;
use std::path::Path;

use serde_yaml::Mapping;

use crate::domain::config::NewKind;
use crate::domain::error::{FmError, R};
use crate::domain::names::{editable_part, sanitize_train_case, untracked_parts};
use crate::domain::tree_types::type_base;
use crate::infra::fs_safe::{join_rel, validate_component};
use crate::infra::scan::list_tracked_subdirs;
use crate::services::mutations::{self, ProjectPlan};
use crate::services::tree::tree_store;
use crate::services::tree::tree_node::is_reserved;

pub const ABS_PREFIX: &str = "@/";

pub struct NodePath {
    pub rel: Vec<String>,
    // The last segment does not exist yet; it stays as written until the run creates it.
    pub create: bool,
}

fn key(s: &str) -> String {
    s.trim().to_lowercase().replace([' ', '_'], "-")
}

// `*` stands for any run of characters, so `*.Teachnology` and `PJ.*_Kestrel` match whatever id the folder has.
fn glob(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.to_lowercase().chars().collect(), name.to_lowercase().chars().collect());
    let (mut pi, mut ni, mut star, mut mark) = (0, 0, None, 0);
    while ni < n.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if pi < p.len() && p[pi] == n[ni] {
            pi += 1;
            ni += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

pub fn segment_matches(folder: &str, segment: &str) -> bool {
    if segment.contains('*') {
        // `700. HOBBIES` still answers to `*.HOBBIES`: a space after the id's dot is only spacing.
        return glob(segment, folder) || glob(segment, &folder.replacen(". ", ".", 1));
    }
    folder.eq_ignore_ascii_case(segment) || key(editable_part(folder)) == key(segment)
}

// The folder a run made from this segment, whose title was cleaned ("*.My Notes" made "03.My-Notes") and has no id past the depth limit.
fn made_from(folder: &str, segment: &str) -> bool {
    let (kind, title) = new_folder(segment);
    let cleaned = sanitize_train_case(&title);
    if title.contains('*') || cleaned.is_empty() {
        return false;
    }
    let head = segment.trim().strip_suffix(title.as_str()).unwrap_or_default();
    segment_matches(folder, &format!("{head}{cleaned}")) || (kind == NewKind::Node && folder.to_lowercase() == cleaned.to_lowercase())
}

// In a review folder a run makes "PJ_Title" whatever the segment's id, so the heading finds that folder again.
fn waits_as(folder: &str, segment: &str) -> bool {
    let title = new_folder(segment).1;
    let cleaned = sanitize_train_case(&title);
    !title.contains('*') && !cleaned.is_empty() && untracked_parts(folder).is_some_and(|(_, title)| key(title) == key(&cleaned))
}

// A whole folder name wins over a title, so the path of "Notes" never ends in "01.Notes".
fn find_child(dir: &Path, segment: &str) -> R<Option<String>> {
    let names = list_tracked_subdirs(dir)?;
    let find = |matches: &dyn Fn(&str) -> bool| names.iter().find(|n| matches(n.as_str())).cloned();
    Ok(find(&|n| n == segment).or_else(|| find(&|n| segment_matches(n, segment))).or_else(|| find(&|n| made_from(n, segment))).or_else(|| find(&|n| waits_as(n, segment))))
}

// What a missing segment creates: a tracker before the number (`PJ.*_Kestrel`, `PJ.006_Kestrel`) makes a worknode, anything else a node.
pub fn new_folder(segment: &str) -> (NewKind, String) {
    let id = |s: &str| s == "*" || (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
    if let Some((tracker, rest)) = segment.split_once('.') {
        if let Some((number, title)) = rest.split_once('_') {
            if !tracker.is_empty() && tracker.bytes().all(|b| b.is_ascii_alphabetic()) && id(number) {
                return (NewKind::Worknode, title.trim().to_string());
            }
        }
        if id(tracker) {
            return (NewKind::Node, rest.trim().to_string());
        }
    }
    (NewKind::Node, segment.trim().to_string())
}

pub fn resolve(root: &Path, heading: &str) -> R<Option<NodePath>> {
    let Some(path) = heading.strip_prefix(ABS_PREFIX) else { return Ok(None) };
    resolve_from(root, &[], path)
}

// `./*.Art/*.Touhou` walks down from the dictionary's own folder and each `../` climbs one level first; a plain name stays a subfolder of the review folder.
pub fn is_relative(heading: &str) -> bool {
    heading.starts_with("./") || heading.starts_with("../")
}

pub fn resolve_relative(root: &Path, dictionary: &[String], heading: &str) -> R<Option<NodePath>> {
    let mut base = dictionary.to_vec();
    let mut rest = heading;
    loop {
        if let Some(r) = rest.strip_prefix("./") {
            rest = r;
        } else if let Some(r) = rest.strip_prefix("../") {
            if base.pop().is_none() {
                return Ok(None);
            }
            rest = r;
        } else {
            break;
        }
    }
    resolve_from(root, &base, rest)
}

pub fn resolve_from(root: &Path, base: &[String], path: &str) -> R<Option<NodePath>> {
    let segments: Vec<&str> = path.split('/').map(str::trim).filter(|s| !s.is_empty()).collect();
    let mut rel: Vec<String> = base.to_vec();
    for (i, segment) in segments.iter().enumerate() {
        let found = find_child(&join_rel(root, &rel), segment)?;
        match found {
            Some(name) => rel.push(name),
            // A wildcard left in the title names no folder to make, so `REC.*` only reaches a support folder that already exists.
            None if i + 1 == segments.len() && !rel.is_empty() && !new_folder(segment).1.is_empty() && !new_folder(segment).1.contains('*') => {
                rel.push((*segment).to_string());
                return Ok(Some(NodePath { rel, create: true }));
            }
            None => return Ok(None),
        }
    }
    Ok((rel.len() > base.len()).then_some(NodePath { rel, create: false }))
}

fn in_words(e: FmError) -> FmError {
    let FmError::Locked { rel_parts, node_type } = e else { return e };
    let kind = match type_base(&node_type) {
        "RES" => "a resources",
        "TPL" => "a templates",
        "CFG" => "a settings",
        _ => "this kind of",
    };
    FmError::InvalidPath { rel_parts, reason: format!("{kind} folder takes no new groups; pick a node, a worknode or a review folder") }
}

// Asks for the refusals of the create and the drop before any file moves, and gives the folder the files would end in when it is known.
// A `fresh` target is a project of the batch: in a review folder it never joins one already there.
pub fn check(root: &Path, data: &Mapping, target: &[String], create: bool, fresh: bool) -> R<Option<Vec<String>>> {
    check_path(root, data, target, create, fresh).map_err(in_words)
}

fn check_path(root: &Path, data: &Mapping, target: &[String], create: bool, fresh: bool) -> R<Option<Vec<String>>> {
    if !create {
        return mutations::landing(data, target);
    }
    let Some((last, parent)) = target.split_last().filter(|(_, parent)| !parent.is_empty()) else {
        return Err(FmError::InvalidPath { rel_parts: target.to_vec(), reason: "a run creates no folder at the storage root".to_string() });
    };
    let at = mutations::locate(root, data, parent)?;
    if at.ghost {
        return Err(FmError::GhostNotAllowed { op: "add node".to_string() });
    }
    let untracked = mutations::holds_untracked(root, data, parent)?;
    if let Some(existing) = find_child(&at.abs, last)?.filter(|_| !(fresh && untracked)) {
        return mutations::landing(data, &[parent, std::slice::from_ref(&existing)].concat());
    }
    if is_reserved(&parent[..1]) {
        return Err(FmError::Reserved { rel_parts: parent.to_vec() });
    }
    if !untracked {
        mutations::guard_frozen(parent, &at.node_type)?;
    }
    let title = sanitize_train_case(&new_folder(last).1);
    if title.is_empty() {
        return Err(FmError::InvalidName { name: last.clone(), reason: "name cannot be empty".to_string() });
    }
    validate_component(&format!("PJ.000_{title}"))?;
    Ok(None)
}

// What a run created or found for each target; a project keeps apart from a dictionary group sent to the same place.
pub type Made = HashMap<(Vec<String>, bool), Vec<String>>;

// Creates the planned folder once per run, and reuses one that appeared since the dry run; `project` carries the owner and date of a batch project.
pub fn ensure(root: &Path, target: &[String], project: Option<&ProjectPlan>, made: &mut Made) -> R<Vec<String>> {
    let slot = (target.to_vec(), project.is_some());
    if let Some(done) = made.get(&slot) {
        return Ok(done.clone());
    }
    let (parent, last) = target.split_at(target.len().saturating_sub(1));
    let last = last.first().ok_or_else(|| FmError::Internal { message: "empty dictionary target".to_string() })?;
    let untracked = mutations::holds_untracked(root, &tree_store::load_paths(root, &[parent.to_vec()])?, parent)?;
    if let Some(existing) = find_child(&join_rel(root, parent), last)?.filter(|_| !(untracked && project.is_some())) {
        let rel = [parent, std::slice::from_ref(&existing)].concat();
        made.insert(slot, rel.clone());
        return Ok(rel);
    }
    let (kind, title) = new_folder(last);
    let created = if untracked {
        let (owner, created) = project.map(|p| (p.owner.clone(), p.created.clone())).unwrap_or_default();
        mutations::add_untracked(root, parent, &ProjectPlan { name: format!("PJ_{}", sanitize_train_case(&title)), files: Vec::new(), owner, created })?
    } else {
        mutations::add_node_named(root, parent, kind, Some(&title))?.select.ok_or_else(|| FmError::Internal { message: format!("{title} was not created") })?
    };
    made.insert(slot, created.clone());
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_match_any_id_and_titles_match_without_it() {
        assert!(segment_matches("03.Teachnology", "*.Teachnology"));
        assert!(segment_matches("PJ.006_Kestrel", "PJ.*_Kestrel"));
        assert!(segment_matches("700. HOBBIES", "*.HOBBIES"));
        assert!(segment_matches("REC.wplace", "REC.*") && segment_matches("RES.Math", "RES.*"));
        assert!(segment_matches("03.Teachnology", "teachnology"));
        assert!(!segment_matches("03.Teachnology", "*.Science"));
        assert!(glob("*", "anything") && glob("a*c", "abbbc") && !glob("a*c", "abd"));
    }

    #[test]
    fn a_missing_segment_reads_as_a_worknode_or_a_node() {
        assert!(matches!(new_folder("PJ.*_Kestrel"), (NewKind::Worknode, t) if t == "Kestrel"));
        assert!(matches!(new_folder("PJ.006_Kestrel"), (NewKind::Worknode, t) if t == "Kestrel"));
        assert!(matches!(new_folder("*.Physics"), (NewKind::Node, t) if t == "Physics"));
        assert!(matches!(new_folder("Physics"), (NewKind::Node, t) if t == "Physics"));
    }

    #[test]
    fn a_relative_heading_walks_down_from_the_dictionary_folder() {
        let dir = crate::test_support::work("node-path-relative");
        let base = vec!["100.WORK".to_string()];
        assert!(is_relative("./*.A") && is_relative("../B") && !is_relative("Docs") && !is_relative("@/100.WORK"));
        let found = resolve_relative(dir.path(), &base, "./*.A/*.Keep").unwrap().unwrap();
        assert_eq!(found.rel, vec!["100.WORK".to_string(), "01.A".to_string(), "01.Keep".to_string()]);
        let up = resolve_relative(dir.path(), &[base[0].clone(), "01.A".to_string()], "../*.B").unwrap().unwrap();
        assert_eq!(up.rel, vec!["100.WORK".to_string(), "02.B".to_string()]);
        assert!(resolve_relative(dir.path(), &base, "./Missing/Deeper").unwrap().is_none());
        assert!(resolve_relative(dir.path(), &[], "../x").unwrap().is_none());
    }

    #[test]
    fn a_full_folder_name_resolves_and_wins_over_a_title() {
        let dir = crate::test_support::work("node-path-full");
        for d in ["400. WORK/01. My Notes", "100.WORK/01.Notes", "100.WORK/Notes"] {
            dir.mkdir(d);
        }
        let found = resolve(dir.path(), "@/400. WORK/01. My Notes").unwrap().unwrap();
        assert_eq!((found.rel, found.create), (vec!["400. WORK".to_string(), "01. My Notes".to_string()], false));
        assert_eq!(resolve(dir.path(), "@/100.WORK/Notes").unwrap().unwrap().rel[1], "Notes");
        let new = resolve(dir.path(), "@/400. WORK/*.Plans").unwrap().unwrap();
        assert_eq!((new.rel, new.create), (vec!["400. WORK".to_string(), "*.Plans".to_string()], true));
    }

    #[test]
    fn a_title_the_app_cleans_is_found_again_instead_of_made_twice() {
        let dir = crate::test_support::work("node-path-clean");
        for title in ["PJ.*_My  odd - (v1.2) ñ: title", "*.12.Angry_Men & co", "*.lab notes"] {
            let heading = format!("@/100.WORK/02.B/{title}");
            let planned = resolve(dir.path(), &heading).unwrap().unwrap();
            assert!(planned.create, "{title}");
            let made = ensure(dir.path(), &planned.rel, None, &mut HashMap::new()).unwrap();
            let again = resolve(dir.path(), &heading).unwrap().unwrap();
            assert_eq!((again.rel, again.create), (made, false), "{title}");
        }
        assert!(made_from("Lab-notes", "*.lab notes") && !made_from("Lab-notes", "PJ.*_lab notes") && !made_from("REC.x", "REC.*"));
    }

    #[test]
    fn only_the_last_segment_may_be_missing_and_the_run_creates_it_once() {
        let dir = crate::test_support::work("node-path");
        let found = resolve(dir.path(), "@/*.WORK/A").unwrap().unwrap();
        assert_eq!((found.rel, found.create), (vec!["100.WORK".to_string(), "01.A".to_string()], false));
        let planned = resolve(dir.path(), "@/100.WORK/PJ.*_Kestrel").unwrap().unwrap();
        assert!(planned.create);
        assert!(resolve(dir.path(), "@/100.WORK/Missing/Deeper").unwrap().is_none());
        let mut made = HashMap::new();
        let created = ensure(dir.path(), &planned.rel, None, &mut made).unwrap();
        assert!(created[1].ends_with("_Kestrel") && dir.path().join(created.join("/")).is_dir());
        assert_eq!(ensure(dir.path(), &planned.rel, None, &mut made).unwrap(), created);
    }
}
