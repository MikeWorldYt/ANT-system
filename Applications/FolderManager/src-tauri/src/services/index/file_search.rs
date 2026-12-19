// A file search answered from the files table while a watcher here keeps it level, and from the disk walk otherwise.
use std::path::{Path, PathBuf};

use super::disk_search::{self, file_matches, in_query, skipped, wants_files, FileHit, CAP};
use super::file_index;
use crate::app::storage_session::Storage;
use crate::domain::error::R;
use crate::domain::search::Query;
use crate::infra::storage::db::{folder_parts, Store};

pub fn search(storage: &Storage, root: &Path, query: &Query, cancelled: impl Fn() -> bool) -> R<Vec<FileHit>> {
    if file_index::ready(root) {
        if let Some(found) = storage.with_reader(|store| from_table(store, root, query, &cancelled))? {
            return Ok(found);
        }
        // A table gone from under the watcher is rebuilt on its next tick; until then the walk answers.
        file_index::forget(root);
    }
    disk_search::search_files_until(root, query, cancelled)
}

// Rows come in the walk's order and pass the walk's own checks, so the first CAP of them are the walk's answer; None without a table.
pub(super) fn from_table(store: &Store, root: &Path, query: &Query, cancelled: &dyn Fn() -> bool) -> R<Option<Vec<FileHit>>> {
    let mut found = Vec::new();
    if !wants_files(query) {
        return Ok(Some(found));
    }
    if !store.has_files()? {
        return Ok(None);
    }
    let mut folder: Option<(String, Vec<String>, PathBuf, bool)> = None;
    store.each_file(&query.text, |key, name| {
        if folder.as_ref().is_none_or(|(held, ..)| held != key) {
            if cancelled() {
                return Ok(true);
            }
            let parts = folder_parts(key);
            let dir = parts.iter().fold(root.to_path_buf(), |dir, part| dir.join(part));
            let open = reached(store, &parts, query)? && in_query(&dir, &parts, query) && query.extra.depth_ok(query.levels(&parts) + 1);
            folder = Some((key.to_string(), parts, dir, open));
        }
        if let Some((_, parts, dir, true)) = &folder {
            if file_matches(dir, name, query) {
                found.push(FileHit { folder: parts.clone(), name: name.to_string() });
            }
        }
        Ok(found.len() >= CAP)
    })?;
    Ok(Some(found))
}

// The walk enters a folder only through parents it did not skip, and reads their hidden flags from the stored tree.
fn reached(store: &Store, parts: &[String], query: &Query) -> R<bool> {
    let chain = store.read_paths(&[parts.to_vec()])?;
    Ok(!(1..=parts.len()).any(|n| skipped(&chain, &parts[..n], query)))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use rusqlite::Connection;

    use super::*;
    use crate::domain::search::parse_query;
    use crate::infra::storage::db::db_path;
    use crate::services::index::file_index::{follow, ready, tick, watched};
    use crate::test_support::{rel, work};

    fn show(hits: Vec<FileHit>) -> Vec<String> {
        hits.into_iter().map(|h| format!("{}/{}", h.folder.join("/"), h.name)).collect()
    }

    fn both(root: &Path, query: &str) -> (Vec<String>, Vec<String>) {
        let query = parse_query(query);
        let store = Store::open_existing(root).unwrap().unwrap();
        (show(from_table(&store, root, &query, &|| false).unwrap().unwrap()), show(disk_search::search_files(root, &query).unwrap()))
    }

    #[test]
    fn the_table_answers_what_the_disk_walk_answers() {
        let yaml = "200.WORK:
  type: NODE-L1
  06.Test-dt:
    type: NODE-L2
    98.Test-dt: {type: NODE-L3}
  Secret:
    type: NODE-L2
    flags: hidden
";
        let dirs = ["200.WORK/06.Test-dt/98.Test-dt/.ant", "200.WORK/06.Test-dt/.ant", "200.WORK/Secret/Deep", "200.WORK/A", "200.WORK/A b", "200.WORK/A-b/c"];
        let dir = crate::test_support::storage("files-table", &dirs, yaml);
        fs::write(dir.path().join("200.WORK/06.Test-dt/98.Test-dt/.ant/info.json"), r#"{"status": "hold"}"#).unwrap();
        let write = |rel: &str| fs::write(dir.path().join(rel), "x").unwrap();
        for rel in ["200.WORK/06.Test-dt/98.Test-dt/Report Final.pdf", "200.WORK/06.Test-dt/98.Test-dt/.report-hidden", "200.WORK/06.Test-dt/.ant/report.json"] {
            write(rel);
        }
        for rel in ["200.WORK/Secret/Deep/report.txt", "200.WORK/report-root.txt", "report-at-root.txt", "200.WORK/A/order 0.txt", "200.WORK/A b/order 1.txt", "200.WORK/A-b/c/order 2.txt"] {
            write(rel);
        }
        for n in 0..CAP + 10 {
            write(&format!("200.WORK/A/report {n:03}.txt"));
        }
        let _watched = watched(dir.path());
        tick(dir.path()).unwrap();
        for query in ["report", "REPORT final", "ext:pdf", "ext:txt order", "in:98.Test-dt report", "in:/200.WORK/A report", "status:hold report", "exclude:A report", "in:Secret report", "nothing"] {
            let (table, walk) = both(dir.path(), query);
            assert_eq!(table, walk, "{query}");
        }
        let (all, _) = both(dir.path(), "report");
        assert_eq!(all.len(), CAP);
        assert_eq!(all[..3], ["200.WORK/report-root.txt", "200.WORK/06.Test-dt/98.Test-dt/Report Final.pdf", "200.WORK/A/report 000.txt"]);
        // A folder's subfolders come before a sibling whose name only extends it, as the walk visits them.
        assert_eq!(both(dir.path(), "order").0, ["200.WORK/A/order 0.txt", "200.WORK/A b/order 1.txt", "200.WORK/A-b/c/order 2.txt"]);
        let (outside, _) = both(dir.path(), "exclude:A report");
        assert_eq!(outside, ["200.WORK/report-root.txt", "200.WORK/06.Test-dt/98.Test-dt/Report Final.pdf"]);
    }

    #[test]
    fn a_missing_table_is_walked_around_then_rebuilt() {
        let dir = work("files-missing");
        fs::write(dir.path().join("100.WORK/02.B/notes.txt"), "x").unwrap();
        let storage = Storage::resolve(dir.path().to_path_buf());
        let _watched = watched(dir.path());
        tick(dir.path()).unwrap();
        Connection::open(db_path(dir.path())).unwrap().execute_batch("DROP TABLE files;").unwrap();
        let found = |q: &str| show(search(&storage, dir.path(), &parse_query(q), || false).unwrap());
        assert_eq!(found("notes"), ["100.WORK/02.B/notes.txt"]);
        assert!(!ready(dir.path()));
        tick(dir.path()).unwrap();
        assert!(ready(dir.path()));
        assert_eq!(found("notes"), ["100.WORK/02.B/notes.txt"]);
        assert!(Store::open_existing(dir.path()).unwrap().unwrap().has_files().unwrap());
    }

    #[test]
    fn changes_the_watcher_reports_reach_the_table() {
        let dir = work("files-follow");
        let write = |rel: &str| fs::write(dir.path().join(rel), "x").unwrap();
        write("100.WORK/02.B/old notes.txt");
        write("100.WORK/03.C/gone notes.txt");
        let _watched = watched(dir.path());
        tick(dir.path()).unwrap();
        fs::rename(dir.path().join("100.WORK/02.B/old notes.txt"), dir.path().join("100.WORK/02.B/new notes.txt")).unwrap();
        fs::remove_dir_all(dir.path().join("100.WORK/03.C")).unwrap();
        dir.mkdir("100.WORK/06.Moved in/Deep");
        write("100.WORK/06.Moved in/Deep/moved notes.txt");
        write("100.WORK/top notes.txt");
        let changed = [&["100.WORK", "02.B", "old notes.txt"][..], &["100.WORK", "02.B", "new notes.txt"], &["100.WORK", "03.C"], &["100.WORK", "06.Moved in"], &["100.WORK", "top notes.txt"]];
        follow(dir.path(), &changed.map(rel), false).unwrap();
        let (table, walk) = both(dir.path(), "notes");
        assert_eq!(table, walk);
        assert_eq!(table, ["100.WORK/top notes.txt", "100.WORK/02.B/new notes.txt", "100.WORK/06.Moved in/Deep/moved notes.txt"]);
        follow(dir.path(), &[rel(&[".ant", "ant.db-wal"])], false).unwrap();
        assert!(ready(dir.path()));
    }
}
