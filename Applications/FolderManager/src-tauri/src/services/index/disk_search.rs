// Walks the folders on disk for the search's slow pass, matching them the way the database search matches its rows.
use std::path::Path;

use serde_yaml::Mapping;

use crate::infra::fs_safe::io_err;
use crate::infra::scan::visible_folders;
use crate::domain::search::{canonical_key, is_list_key, Query, LIST_SEPARATOR};
use crate::domain::tree_types::flags_in;
use crate::domain::config::HIDDEN_FLAG;
use crate::domain::error::R;
use crate::infra::storage::info::read_info;
use crate::services::tree::tree_store::{self, get_node};

// Past this many matches the walk stops, so a broad search cannot grow the list without bound.
pub(super) const CAP: usize = 300;

#[derive(Debug, serde::Serialize)]
pub struct FileHit {
    pub folder: Vec<String>,
    pub name: String,
}

pub fn search_disk(root: &Path, query: &Query) -> R<Vec<Vec<String>>> {
    let mut found = Vec::new();
    search_disk_each(root, query, || false, |parts| found.push(parts.to_vec()))?;
    Ok(found)
}

// Hands each match over as soon as the walk reaches it, so a caller can show it before the walk ends; `cancelled` is checked per folder so a stale search stops.
pub fn search_disk_each(root: &Path, query: &Query, cancelled: impl Fn() -> bool, mut on_hit: impl FnMut(&[String])) -> R<()> {
    let data = tree_store::load(root)?;
    let mut count = 0;
    visit(root, &mut Vec::new(), &data, query, &mut |folder, parts| {
        let kind = || get_node(&data, parts).and_then(|node| node.get("type")).and_then(serde_yaml::Value::as_str);
        if matches(folder, parts, query) && query.extra.type_ok(kind()) {
            on_hit(parts);
            count += 1;
        }
        count >= CAP || cancelled()
    })?;
    Ok(())
}

pub fn search_files(root: &Path, query: &Query) -> R<Vec<FileHit>> {
    search_files_until(root, query, || false)
}

pub fn search_files_until(root: &Path, query: &Query, cancelled: impl Fn() -> bool) -> R<Vec<FileHit>> {
    let mut found = Vec::new();
    if !wants_files(query) {
        return Ok(found);
    }
    let data = tree_store::load(root)?;
    let mut failure = None;
    visit(root, &mut Vec::new(), &data, query, &mut |folder, parts| {
        if in_query(folder, parts, query) && query.extra.depth_ok(query.levels(parts) + 1) {
            match list_files(folder) {
                Ok(names) => found.extend(names.into_iter().filter(|name| file_matches(folder, name, query)).map(|name| FileHit { folder: parts.to_vec(), name })),
                Err(e) => failure = Some(e),
            }
        }
        failure.is_some() || found.len() >= CAP || cancelled()
    })?;
    match failure {
        Some(e) => Err(e),
        None => {
            found.truncate(CAP);
            Ok(found)
        }
    }
}

// A file search needs words, an extension or a file filter: scope and info filters alone only narrow which folders are read.
pub(super) fn wants_files(query: &Query) -> bool {
    !query.extra.folders_only() && !(query.text.is_empty() && query.exts.is_empty() && !query.extra.picks_files())
}

// Visits every folder that is not hidden, parents first; `stop` returning true ends the walk.
fn visit(dir: &Path, parts: &mut Vec<String>, data: &Mapping, query: &Query, stop: &mut dyn FnMut(&Path, &[String]) -> bool) -> R<bool> {
    for name in visible_folders(dir)? {
        let folder = dir.join(&name);
        parts.push(name);
        if skipped(data, parts, query) {
            parts.pop();
            continue;
        }
        let done = stop(&folder, parts) || visit(&folder, parts, data, query, stop)?;
        parts.pop();
        if done {
            return Ok(true);
        }
    }
    Ok(false)
}

// A hidden, excluded or out-of-scope folder is neither matched nor read, and the walk never enters it.
pub(super) fn skipped(data: &Mapping, parts: &[String], query: &Query) -> bool {
    query.excludes(parts) || query.outside_scope(parts) || !query.extra.depth_ok(query.levels(parts)) || get_node(data, parts).is_some_and(|node| flags_in(node).iter().any(|f| f == HIDDEN_FLAG))
}

// Dot files are the system's own (.ant, thumbnails), so they never show up as results.
pub(super) fn list_files(dir: &Path) -> R<Vec<String>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return Ok(Vec::new()),
        Err(e) => return Err(io_err("list folder", dir, &e)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| io_err("list folder", dir, &e))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with('.') && entry.file_type().is_ok_and(|t| t.is_file()) {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

fn matches(folder: &Path, parts: &[String], query: &Query) -> bool {
    let name = parts.last().map_or("", String::as_str);
    !query.wants_files_only()
        && name_matches(name, query)
        && in_query(folder, parts, query)
        && (!query.extra.has_dates() || std::fs::metadata(folder).is_ok_and(|m| query.extra.meta_ok(&m, false)))
}

// Metadata is read last, only for names that already match, since it costs a call per file.
pub(super) fn file_matches(folder: &Path, name: &str, query: &Query) -> bool {
    query.ext_matches(name)
        && name_matches(name, query)
        && (!query.extra.needs_meta() || std::fs::metadata(folder.join(name)).is_ok_and(|m| query.extra.meta_ok(&m, true)))
}

fn name_matches(name: &str, query: &Query) -> bool {
    query.extra.name_ok(name) && query.text.iter().all(|word| contains(name, word))
}

// The folder's place and info decide whether it, or the files inside it, can match.
pub(super) fn in_query(folder: &Path, parts: &[String], query: &Query) -> bool {
    let in_scope = match &query.scope {
        Some(scope) => scope_matches(parts, scope),
        None => true,
    };
    in_scope && (query.filters.is_empty() || filters_match(folder, &query.filters))
}

// A scope is a folder name or number at any level; with a slash, or a leading one, it is a path from the storage root.
fn scope_matches(parts: &[String], scope: &str) -> bool {
    let trimmed = scope.trim_matches('/');
    if scope.starts_with('/') || trimmed.contains('/') {
        let path = parts.join("/");
        return path.eq_ignore_ascii_case(trimmed) || starts(&path, &format!("{trimmed}/"));
    }
    let numbered = format!(".{trimmed}");
    parts.iter().any(|part| starts(part, trimmed) || contains(part, &numbered))
}

// Filters live in the folder's info.json, the only place a folder off the database can hold them.
fn filters_match(folder: &Path, filters: &[(String, String)]) -> bool {
    let Some(info) = read_info(folder) else { return false };
    filters.iter().all(|(key, wanted)| info.fields.iter().any(|field| canonical_key(&field.key) == *key && value_matches(key, &field.value, wanted)))
}

// A value written as "=text" is a picked value and must match whole; plain text matches anywhere inside.
fn value_matches(key: &str, field: &str, wanted: &str) -> bool {
    match wanted.strip_prefix('=') {
        Some(whole) if is_list_key(key) => field.split(LIST_SEPARATOR).any(|item| item.eq_ignore_ascii_case(whole)),
        Some(whole) => field.eq_ignore_ascii_case(whole),
        None => contains(field, wanted),
    }
}

// Compared byte-wise ignoring ASCII case, so neither side is copied into a lowercase string per name.
fn starts(text: &str, prefix: &str) -> bool {
    text.as_bytes().get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn contains(text: &str, part: &str) -> bool {
    part.is_empty() || text.as_bytes().windows(part.len()).any(|w| w.eq_ignore_ascii_case(part.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::search::parse_query;
    use crate::test_support::TempDir;

    fn paths(found: Vec<Vec<String>>) -> Vec<String> {
        found.into_iter().map(|parts| parts.join("/")).collect()
    }

    #[test]
    fn disk_folders_match_by_name_scope_and_info_like_the_database() {
        let dir = TempDir::new("disk-search");
        dir.mkdir("200.WORK/06.Test-dt/98.Test-dt/New folder");
        dir.mkdir("200.WORK/06.Test-dt/PJ.013_New-Node/.ant");
        std::fs::write(dir.path().join("200.WORK/06.Test-dt/PJ.013_New-Node/.ant/info.json"), r#"{"status": "hold"}"#).unwrap();
        let found = |q: &str| paths(search_disk(dir.path(), &parse_query(q)).unwrap());
        assert_eq!(found("new"), ["200.WORK/06.Test-dt/98.Test-dt/New folder", "200.WORK/06.Test-dt/PJ.013_New-Node"]);
        assert_eq!(found("in:200.WORK new").len(), 2);
        assert_eq!(found("in:200.WORK/06.Test-dt/98.Test-dt new"), ["200.WORK/06.Test-dt/98.Test-dt/New folder"]);
        assert!(found("in:300.ACADEMIC new").is_empty());
        assert_eq!(found("status:hold"), ["200.WORK/06.Test-dt/PJ.013_New-Node"]);
        assert!(found("status:done").is_empty());
    }

    #[test]
    fn a_picked_owner_matches_one_of_several_whole() {
        assert!(value_matches("owner", "Ana, Bo Studio", "=bo studio"));
        assert!(!value_matches("owner", "Ana, Bo Studio", "=bo"));
        assert!(value_matches("owner", "Ana, Bo Studio", "bo"));
    }

    #[test]
    fn files_are_found_with_their_folder_and_skip_hidden_places() {
        let yaml = "200.WORK:
  type: NODE-L1
  06.Test-dt:
    type: NODE-L2
    98.Test-dt: {type: NODE-L3}
  Secret:
    type: NODE-L2
    flags: hidden
";
        let dir = crate::test_support::storage("disk-files", &["200.WORK/06.Test-dt/98.Test-dt", "200.WORK/06.Test-dt/.ant", "200.WORK/Secret"], yaml);
        let write = |rel: &str| std::fs::write(dir.path().join(rel), "x").unwrap();
        write("200.WORK/06.Test-dt/98.Test-dt/Report Final.pdf");
        write("200.WORK/06.Test-dt/98.Test-dt/.report-hidden");
        write("200.WORK/06.Test-dt/.ant/report.json");
        write("200.WORK/Secret/report.txt");
        write("200.WORK/report-root.txt");
        let found = |q: &str| -> Vec<(String, String)> {
            search_files(dir.path(), &parse_query(q)).unwrap().into_iter().map(|h| (h.folder.join("/"), h.name)).collect()
        };
        assert_eq!(
            found("report"),
            [("200.WORK".to_string(), "report-root.txt".to_string()), ("200.WORK/06.Test-dt/98.Test-dt".to_string(), "Report Final.pdf".to_string())]
        );
        assert_eq!(found("report final").len(), 1);
        assert!(found("in:300.ACADEMIC report").is_empty());
        assert_eq!(found("in:98.Test-dt report").len(), 1);
        assert!(found("status:hold").is_empty());
    }

    #[test]
    fn nothing_under_a_hidden_node_is_walked_for_folders_or_files() {
        let yaml = "200.WORK:
  type: NODE-L1
  Open: {type: NODE-L2}
  Secret:
    type: NODE-L2
    flags: hidden
    Deep: {type: NODE-L3}
";
        let dir = crate::test_support::storage("disk-hidden-deep", &["200.WORK/Open", "200.WORK/Secret/Deep"], yaml);
        std::fs::write(dir.path().join("200.WORK/Open/deep-open.txt"), "x").unwrap();
        std::fs::write(dir.path().join("200.WORK/Secret/Deep/deep-secret.txt"), "x").unwrap();
        assert_eq!(paths(search_disk(dir.path(), &parse_query("open")).unwrap()), ["200.WORK/Open"]);
        for q in ["deep", "secret", "in:Secret deep", "in:/200.WORK/Secret deep"] {
            assert!(search_disk(dir.path(), &parse_query(q)).unwrap().is_empty(), "{q}");
        }
        let files = |q: &str| search_files(dir.path(), &parse_query(q)).unwrap().into_iter().map(|h| h.name).collect::<Vec<_>>();
        assert_eq!(files("deep"), ["deep-open.txt"]);
        assert!(files("in:Secret deep").is_empty());
    }
}
