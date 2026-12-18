// Where a new worknode could go when the agent knows only its name: ranks the storage's nodes and owners from what the app already holds, and writes nothing.
use std::collections::HashMap;
use std::path::Path;

use serde::Serialize;

use super::write::quoted;
use super::Server;
use crate::domain::config::OWNER_KEYS;
use crate::domain::error::R;
use crate::domain::names::{editable_part, sanitize_train_case};
use crate::domain::search::parse_query;
use crate::domain::tree_types::type_base;
use crate::infra::storage::info::field_of;
use crate::services::automations::dictionary::{self, Entry};
use crate::services::bridge::{client, UiCall};
use crate::services::tree::tree_node::{build_tree, fill_children, TreeNode};
use crate::services::tree::tree_store;

const MAX_PICKS: usize = 3;
const MAX_OWNERS: usize = 10;
const RECENT: usize = 5;
pub(super) const UNKNOWN: &str = "unknown";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Candidate {
    pub rel_parts: Vec<String>,
    pub path: String,
    pub score: u32,
    pub reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OwnerPick {
    pub owner: String,
    pub worknodes: usize,
    pub reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Placement {
    pub candidates: Vec<Candidate>,
    pub owner: String,
    pub owners: Vec<OwnerPick>,
    pub known_owners: Vec<String>,
    pub warnings: Vec<String>,
}

// What the ranking reads besides the tree, gathered by the caller so the tests can feed it.
pub(super) struct Signals {
    pub tagged: Vec<(String, Vec<Vec<String>>)>,
    pub open: Option<Vec<String>>,
    pub warnings: Vec<String>,
}

pub(super) fn suggest(server: &Server, name: &str, hint: &str) -> R<serde_json::Value> {
    server.read(|storage, root| {
        let data = tree_store::load(root)?;
        let mut tree = build_tree(root, &data, false)?;
        fill_children(root, &data, &mut tree.nodes)?;
        let wanted = words(hint);
        let mut warnings = Vec::new();
        let tagged = storage.with_reader(|store| wanted.iter().map(|w| store.search(&parse_query(&format!("tag:{w}"))).map(|paths| (w.clone(), paths))).collect::<R<Vec<_>>>());
        let tagged = tagged.unwrap_or_else(|e| {
            warnings.push(format!("The search index could not be read, so tags were not compared: {e}"));
            Vec::new()
        });
        Ok(rank(root, &tree.nodes, name, hint, Signals { tagged, open: open_folder(server, root), warnings }))
    })
}

// The window is optional: with no app open, or another storage in it, the ranking only loses that one signal.
fn open_folder(server: &Server, root: &Path) -> Option<Vec<String>> {
    let state = client::send(server.bridge.as_ref().ok()?, root, UiCall::GetState).ok()?;
    let tab = usize::try_from(state["activeTab"].as_u64()?).ok()?;
    serde_json::from_value(state["tabs"][tab]["relParts"].clone()).ok()
}

pub(super) fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).filter(|w| w.chars().count() >= 2) {
        if !out.contains(&word) {
            out.push(word);
        }
    }
    out
}

// Plurals and longer forms still meet ("school" finds "Schools"), but short words must match whole so "art" never finds "Party".
fn same(a: &str, b: &str) -> bool {
    a == b || (a.chars().count().min(b.chars().count()) >= 4 && (a.starts_with(b) || b.starts_with(a)))
}

fn hits<'a>(wanted: &'a [String], text: &str) -> Vec<&'a str> {
    let have = words(text);
    wanted.iter().filter(|w| have.iter().any(|h| same(w, h))).map(String::as_str).collect()
}

fn is_worknode(n: &TreeNode) -> bool {
    n.node_type.as_ref().is_some_and(|t| type_base(&t.raw) == "WKB")
}

// The same rule add_worknode enforces: a node that is not frozen, reserved or a ghost, and that may take a child.
fn takes_worknodes(n: &TreeNode) -> bool {
    !n.ghost && !n.locked && !n.reserved && n.node_type.as_ref().is_some_and(|t| type_base(&t.raw) == "NODE") && (n.actions.add_child || n.actions.add_folder)
}

// Hidden and reserved folders are left out with everything under them, as search leaves them out.
fn flatten<'a>(nodes: &'a [TreeNode], out: &mut Vec<&'a TreeNode>) {
    for node in nodes.iter().filter(|n| !n.file && !n.hidden && !n.reserved) {
        out.push(node);
        if let Some(kids) = &node.children {
            flatten(kids, out);
        }
    }
}

fn owners_of(n: &TreeNode) -> Vec<String> {
    let raw = n.info.as_ref().and_then(|i| field_of(i, &OWNER_KEYS)).unwrap_or("");
    raw.split(',').map(str::trim).filter(|o| !o.is_empty() && !o.eq_ignore_ascii_case(UNKNOWN)).map(str::to_string).collect()
}

struct Scores(HashMap<Vec<String>, (u32, Vec<String>)>);

impl Scores {
    // Only places a worknode may go are scored; a signal pointing anywhere else is dropped.
    fn add(&mut self, rel: &[String], points: u32, reason: String) {
        if let Some((score, reasons)) = self.0.get_mut(rel) {
            *score += points;
            if !reasons.contains(&reason) {
                reasons.push(reason);
            }
        }
    }
}

fn entry_words(e: &Entry) -> String {
    let mut parts = vec![e.folder.replace("NODE^.", " ").replace("NODE.", " ")];
    parts.extend(e.terms.iter().chain(&e.topics).chain(&e.only).cloned());
    parts.extend(e.derived.iter().map(|(form, _)| form.clone()));
    parts.join(" ")
}

// Only the entries a folder's own file writes count for it, so an inherited entry is not scored once per folder below.
fn score_dictionaries(root: &Path, folders: &[&TreeNode], wanted: &[String], scores: &mut Scores, warnings: &mut Vec<String>) {
    let places = std::iter::once(Vec::new()).chain(folders.iter().map(|n| n.rel_parts.clone()));
    for place in places.filter(|p| dictionary::file_of(root, p).is_file()) {
        let shown = quoted(&format!("/{}", place.join("/")));
        let (own, entries) = match dictionary::read_specs(root, &place).and_then(|own| Ok((own.unwrap_or_default(), dictionary::load(root, &place)?))) {
            Ok(read) => read,
            Err(e) => {
                warnings.push(format!("The dictionary of {shown} could not be read: {e}"));
                continue;
            }
        };
        for entry in entries.iter().filter(|e| own.iter().any(|s| s.folder.eq_ignore_ascii_case(&e.folder))) {
            let Some(word) = hits(wanted, &entry_words(entry)).first().copied() else { continue };
            match &entry.node {
                Some(target) => scores.add(target, 5, format!("the dictionary of {shown} sends {} here", quoted(word))),
                None => scores.add(&place, 4, format!("its dictionary groups {} under {}", quoted(word), quoted(&entry.folder))),
            }
        }
    }
}

struct Owner {
    name: String,
    parents: Vec<Vec<String>>,
}

// An owner matches when the hint holds all its words, or one of them long enough to tell owners apart.
fn owner_match(wanted: &[String], owner: &str) -> Option<bool> {
    let own = words(owner);
    let found: Vec<&String> = own.iter().filter(|o| wanted.iter().any(|w| same(w, o))).collect();
    if !own.is_empty() && found.len() == own.len() {
        return Some(true);
    }
    found.iter().any(|o| o.chars().count() >= 4).then_some(false)
}

fn known_owners(worknodes: &[&TreeNode]) -> Vec<Owner> {
    let mut by_key: HashMap<String, usize> = HashMap::new();
    let mut owners: Vec<Owner> = Vec::new();
    for wkb in worknodes {
        let parent = wkb.rel_parts[..wkb.rel_parts.len() - 1].to_vec();
        for name in owners_of(wkb) {
            let at = *by_key.entry(name.to_lowercase()).or_insert_with(|| {
                owners.push(Owner { name: name.clone(), parents: Vec::new() });
                owners.len() - 1
            });
            owners[at].parents.push(parent.clone());
        }
    }
    owners.sort_by(|a, b| b.parents.len().cmp(&a.parents.len()).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    owners
}

pub(super) fn rank(root: &Path, nodes: &[TreeNode], name: &str, hint: &str, signals: Signals) -> Placement {
    let Signals { tagged, open, mut warnings } = signals;
    let mut all = Vec::new();
    flatten(nodes, &mut all);
    let worknodes: Vec<&TreeNode> = all.iter().copied().filter(|n| is_worknode(n) && n.rel_parts.len() > 1).collect();
    let places: Vec<&TreeNode> = all.iter().copied().filter(|n| takes_worknodes(n)).collect();
    let mut scores = Scores(places.iter().map(|n| (n.rel_parts.clone(), (0, Vec::new()))).collect());
    let (wanted, named) = (words(hint), words(name));
    let titles: HashMap<&[String], &str> = all.iter().map(|n| (n.rel_parts.as_slice(), editable_part(&n.name))).collect();
    for place in &places {
        let title = editable_part(&place.name);
        for word in hits(&wanted, title) {
            scores.add(&place.rel_parts, 6, format!("its name matches {}", quoted(word)));
        }
        for word in hits(&named, title) {
            scores.add(&place.rel_parts, 2, format!("its name shares {} with the new worknode", quoted(word)));
        }
        for end in 1..place.rel_parts.len() {
            let above = titles.get(&place.rel_parts[..end]).copied().unwrap_or("");
            if !hits(&wanted, above).is_empty() {
                scores.add(&place.rel_parts, 2, format!("it is inside {}", quoted(&place.rel_parts[end - 1])));
            }
        }
    }
    score_dictionaries(root, &all, &wanted, &mut scores, &mut warnings);
    for (word, paths) in &tagged {
        for path in paths.iter().filter(|p| p.len() > 1) {
            scores.add(&path[..path.len() - 1], 3, format!("it holds worknodes tagged {}", quoted(word)));
        }
    }
    let owners = known_owners(&worknodes);
    let mut matched: Vec<(bool, &Owner)> = owners.iter().filter_map(|o| owner_match(&wanted, &o.name).map(|full| (full, o))).collect();
    matched.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.parents.len().cmp(&a.1.parents.len())));
    for (_, owner) in &matched {
        for parent in &owner.parents {
            scores.add(parent, 4, format!("it holds worknodes of {}", quoted(&owner.name)));
        }
    }
    let mut held: HashMap<&[String], usize> = HashMap::new();
    for wkb in &worknodes {
        *held.entry(&wkb.rel_parts[..wkb.rel_parts.len() - 1]).or_default() += 1;
    }
    for (parent, count) in &held {
        scores.add(parent, 1, format!("it holds {count} worknodes"));
    }
    // The info.json date is what the app writes at creation; the disk time only breaks ties, as copies reset it.
    let mut recent = worknodes.clone();
    recent.sort_by_key(|n| std::cmp::Reverse((n.info.as_ref().and_then(|i| field_of(i, &["created"])).unwrap_or("").to_string(), n.stamps.created.unwrap_or(0))));
    let mut fresh: HashMap<&[String], u32> = HashMap::new();
    for wkb in recent.iter().take(RECENT) {
        *fresh.entry(&wkb.rel_parts[..wkb.rel_parts.len() - 1]).or_default() += 1;
    }
    for (parent, count) in &fresh {
        scores.add(parent, (*count).min(2), "the latest worknodes were made here".to_string());
    }
    if let Some(open) = &open {
        if let Some(end) = (1..=open.len()).rev().find(|end| scores.0.contains_key(&open[..*end])) {
            scores.add(&open[..end], 3, "it is open in the window".to_string());
        }
    }
    let candidates = pick(scores, &all, name, &mut warnings);
    if candidates.is_empty() {
        warnings.push("Nothing in the storage points to a place for it; ask the user where it goes, or offer the main categories from get_tree".to_string());
    }
    let owner = matched.first().map_or_else(|| UNKNOWN.to_string(), |(_, o)| o.name.clone());
    let owners_out = matched
        .iter()
        .take(MAX_PICKS)
        .map(|(full, o)| OwnerPick { owner: o.name.clone(), worknodes: o.parents.len(), reason: format!("the hint {} it", if *full { "names" } else { "partly names" }) })
        .collect();
    Placement { candidates, owner, owners: owners_out, known_owners: owners.iter().take(MAX_OWNERS).map(|o| o.name.clone()).collect(), warnings }
}

// Weak signals only fill the list when nothing strong was found, so a lone "holds worknodes" never sits beside a name match.
fn pick(scores: Scores, all: &[&TreeNode], name: &str, warnings: &mut Vec<String>) -> Vec<Candidate> {
    let mut ranked: Vec<(Vec<String>, u32, Vec<String>)> = scores.0.into_iter().filter(|(_, (score, _))| *score > 0).map(|(rel, (score, reasons))| (rel, score, reasons)).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.len().cmp(&a.0.len())).then_with(|| a.0.cmp(&b.0)));
    let floor = ranked.first().map_or(0, |best| best.1 / 3);
    let title = sanitize_train_case(name).to_lowercase();
    ranked
        .into_iter()
        .filter(|r| r.1 >= floor.max(1))
        .take(MAX_PICKS)
        .map(|(rel, score, reasons)| {
            let path = rel.join("/");
            let taken = all.iter().any(|n| is_worknode(n) && n.rel_parts.len() == rel.len() + 1 && n.rel_parts.starts_with(&rel) && n.name.split_once('_').is_some_and(|(_, t)| t.to_lowercase() == title));
            if taken {
                warnings.push(format!("{} already holds a worknode named {}", quoted(&format!("/{path}")), quoted(name)));
            }
            Candidate { rel_parts: rel, path, score, reason: reasons.join("; ") }
        })
        .collect()
}
