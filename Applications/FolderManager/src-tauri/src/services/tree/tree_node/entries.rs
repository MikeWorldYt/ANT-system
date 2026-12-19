// What one tree level lists: disk folders merged with tree entries, review links and files, in their display order.
use std::collections::{BTreeSet, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use serde_yaml::Mapping;

use super::{lists_files, stamps_from, Stamps};
use crate::domain::config::{is_hidden_dir, HIDDEN_FLAG, HIDDEN_LIST_FILE, LINK_FAVORITES_FILENAME, LINK_HIDDEN_FILENAME, REVIEW_FOLDER};
use crate::domain::error::R;
use crate::domain::names::{is_system_root_name, numeric_id, support_kind};
use crate::domain::tree_types::{child_entries, flags_in, META_KEYS};
use crate::infra::fs_safe::join_rel;
use crate::infra::link_list;
use crate::infra::scan::{git_by_path, is_git_marker, is_real_dir_entry, listed, read_folder};
use crate::services::tree::review_links;
use crate::services::tree::tree_store::get_node;

pub(super) struct Entry {
    pub(super) name: String,
    pub(super) on_disk: bool,
    pub(super) in_yaml: bool,
    pub(super) link: Option<Vec<String>>,
    pub(super) favorite: bool,
    pub(super) hidden: bool,
    pub(super) file: bool,
    pub(super) concealed: bool,
    pub(super) stamps: Option<Stamps>,
}

// None when the listing was cancelled while the folder was read.
pub(super) fn level_entries(root: &Path, data: &Mapping, parent: &[String], limit: usize, cancelled: &dyn Fn() -> bool) -> R<Option<Vec<Entry>>> {
    let disk_dir = join_rel(root, parent);
    // The root holds only the folders and the app itself, whose files are not the user's to browse.
    let wants_files = !parent.is_empty() && lists_files(parent);
    let (disk, listed_files) = if disk_dir.is_dir() {
        let Some(read) = read_folder(&disk_dir, wants_files, cancelled)? else { return Ok(None) };
        read
    } else {
        (Vec::new(), Vec::new())
    };
    let yaml: Vec<&str> = get_node(data, parent)
        .map(|m| child_entries(m).map(|(k, _)| k).collect())
        .unwrap_or_default();
    // A hidden folder keeps its tree entry but is not listed, so nothing below it is read either.
    let hidden_here: BTreeSet<&str> = get_node(data, parent)
        .map(|m| child_entries(m).filter(|(_, c)| flags_in(c).iter().any(|f| f == HIDDEN_FLAG)).map(|(k, _)| k).collect())
        .unwrap_or_default();
    // A disk folder named like a meta key has no tree entry of its own, and the trash is never a node.
    let names: BTreeSet<&str> = disk
        .iter()
        .map(String::as_str)
        .filter(|d| !META_KEYS.contains(d))
        .chain(yaml.iter().copied().filter(|k| !is_hidden_dir(k)))
        .filter(|name| !hidden_here.contains(name))
        .filter(|name| !(parent.is_empty() && is_hidden_system_root(name)))
        .collect();
    let link_entries: Vec<Entry> = if matches!(parent, [top] if top.eq_ignore_ascii_case(REVIEW_FOLDER)) {
        let starred: HashSet<String> = link_list::read(root, LINK_FAVORITES_FILENAME)?.into_iter().collect();
        let hidden_links: HashSet<String> = link_list::read(root, LINK_HIDDEN_FILENAME)?.into_iter().collect();
        let hidden: HashSet<String> = review_links::hidden_categories(root).into_iter().collect();
        let favorites_shown = review_links::favorites_shown(root);
        let links = review_links::links(root, data)?;
        // A starred link brings its category's top link along, so the group keeps its heading under a hidden category.
        let starred_categories: HashSet<String> = links
            .iter()
            .filter(|(name, _)| favorites_shown && starred.contains(name))
            .map(|(_, owner)| owner[0].clone())
            .collect();
        links
            .into_iter()
            .filter(|(name, owner)| {
                let kept_as_favorite = favorites_shown && starred.contains(name);
                let kept_as_heading = owner.len() == 1 && starred_categories.contains(&owner[0]);
                (kept_as_favorite || kept_as_heading || !hidden.contains(&owner[0])) && !names.contains(name.as_str())
            })
            .map(|(name, owner)| Entry { favorite: starred.contains(&name), hidden: hidden_links.contains(&name), name, on_disk: true, in_yaml: false, link: Some(owner), file: false, concealed: false, stamps: None })
            .collect()
    } else {
        Vec::new()
    };

    let file_entries: Vec<Entry> = disk_files(&disk_dir, listed_files)
        .into_iter()
        .map(|(name, concealed, stamps)| Entry { name, on_disk: true, in_yaml: false, link: None, favorite: false, hidden: false, file: true, concealed, stamps: Some(stamps) })
        .collect();
    let yaml_names: HashSet<&str> = yaml.iter().copied().collect();
    let mut entries: Vec<Entry> = names
        .into_iter()
        .map(|name| Entry {
            name: name.to_string(),
            // The disk names come sorted, so a large level is not scanned once per name.
            on_disk: disk.binary_search_by(|d| d.as_str().cmp(name)).is_ok(),
            in_yaml: yaml_names.contains(name),
            link: None,
            favorite: false,
            hidden: false,
            file: false,
            concealed: false,
            stamps: None,
        })
        .filter(|e| !(e.on_disk && !e.in_yaml && is_linked_folder(&e.name) && !is_untracked_review(&e.name, parent.len(), limit)))
        .chain(link_entries)
        .chain(file_entries)
        .collect();
    entries.sort_by_cached_key(|e| (tail_rank(&e.name), natural_key(&e.name)));
    Ok(Some(entries))
}

// The chevron and the git mark from one look at the folder: the snapshot's listing, else one read that stops once both are known.
pub(super) fn probe(dir: &Path, data: &Mapping, rel: &[String], limit: usize) -> (bool, bool) {
    let yaml: Vec<(&str, bool)> = get_node(data, rel)
        .map(|m| child_entries(m).map(|(k, c)| (k, flags_in(c).iter().any(|f| f == HIDDEN_FLAG))).collect())
        .unwrap_or_default();
    // The review root also lists links that live outside its own folder, so it always opens.
    let by_yaml = matches!(rel, [top] if top.eq_ignore_ascii_case(REVIEW_FOLDER)) || yaml.iter().any(|(k, hidden)| !hidden && !is_hidden_dir(k));
    let shown = |name: &str| {
        !META_KEYS.contains(&name)
            && !yaml.iter().any(|(k, hidden)| *hidden && *k == name)
            && (!is_linked_folder(name) || is_untracked_review(name, rel.len(), limit))
    };
    // A listing without a shown folder is read again, as the root backup rule may have left out one the chevron counts.
    let cached = listed(dir, |folders, git| Some((by_yaml || folders.iter().any(|n| shown(n.as_str())), git?))).flatten();
    if let Some(answer) = cached.filter(|(folders, _)| *folders) {
        return answer;
    }
    // An unreadable folder offers nothing here; opening it reports why.
    let Ok(read) = fs::read_dir(dir) else { return (by_yaml, git_by_path(dir)) };
    let (mut folders, mut git) = (by_yaml, false);
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        git |= is_git_marker(&name);
        folders = folders || (entry.file_type().is_ok_and(|t| t.is_dir()) && !is_hidden_dir(&name) && shown(name.as_str()) && is_real_dir_entry(&entry));
        if folders && git {
            break;
        }
    }
    (folders, git)
}

// Compares the first run of digits as a number, so PJ.999 comes before PJ.1000.
pub(super) fn natural_key(name: &str) -> (String, u64, String) {
    let start = name.find(|c: char| c.is_ascii_digit()).unwrap_or(name.len());
    let digits = name[start..].bytes().take_while(u8::is_ascii_digit).count();
    let number = name[start..start + digits].parse().unwrap_or(0);
    (name[..start].to_string(), number, name[start + digits..].to_string())
}

// Support folders (REV., RES., TPL. and the numeric ids older storages use) and the 998/999 root ones always close a list, after worknodes and unnumbered folders too.
fn is_tail(name: &str) -> bool {
    support_kind(name).is_some() || numeric_id(name).is_some_and(|n| n == 998 || n == 999)
}

// Inside the tail, support folders keep a fixed order so every level reads the same way.
const SUPPORT_ORDER: [&str; 5] = ["REC", "SS", "RES", "REV", "TPL"];

fn tail_rank(name: &str) -> usize {
    if !is_tail(name) {
        return 0;
    }
    support_kind(name).and_then(|kind| SUPPORT_ORDER.iter().position(|k| *k == kind)).map_or(SUPPORT_ORDER.len() + 1, |at| at + 1)
}

// The tree stops at the depth limit, so the review folder of a deepest node lives on disk only and is listed from there.
pub(super) fn is_untracked_review(name: &str, parent_len: usize, limit: usize) -> bool {
    parent_len >= limit && support_kind(name) == Some("REV")
}

fn is_linked_folder(name: &str) -> bool {
    matches!(support_kind(name), Some("REV" | "RES" | "SS" | "REC"))
}

// Folders also list their files, each marked when it is hidden, so the views can fade it or leave it out.
fn disk_files(dir: &Path, listed: Vec<fs::DirEntry>) -> Vec<(String, bool, Stamps)> {
    let exe = std::env::current_exe().ok();
    let mut files = Vec::new();
    for entry in listed {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == HIDDEN_LIST_FILE || exe.as_deref().is_some_and(|exe| is_running_app(exe, dir, &entry.file_name())) {
            continue;
        }
        let stamps = entry.metadata().map(|meta| stamps_from(&meta, true)).unwrap_or_default();
        files.push((name, crate::services::downloads::is_concealed(&entry), stamps));
    }
    files
}

// The app can sit inside the storage it manages; listing its own executable would show the app inside itself.
fn is_running_app(exe: &Path, dir: &Path, name: &OsStr) -> bool {
    exe.file_name().is_some_and(|exe_name| exe_name.eq_ignore_ascii_case(name))
        && exe.parent().is_some_and(|parent| fs::canonicalize(parent).ok() == fs::canonicalize(dir).ok())
}

// The 9xx root folders are the app's; 998.Review stays listed because its links are what the user browses.
fn is_hidden_system_root(name: &str) -> bool {
    is_system_root_name(name) && !name.eq_ignore_ascii_case(REVIEW_FOLDER)
}
