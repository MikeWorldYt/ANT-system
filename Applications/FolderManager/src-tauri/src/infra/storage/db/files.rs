// The files of every visible folder, kept in their own table so a file search reads rows instead of walking the disk.
// Only added beside the other tables, so older builds and other tools never notice it; a missing one is rebuilt.
use rusqlite::{params, params_from_iter, OptionalExtension};

use super::query::like_escape;
use super::{db_err, Store};
use crate::domain::error::R;

// A folder's row with an empty name marks it as listed, so a folder without files is still known; no file has an empty name.
const TABLE: &str = "CREATE TABLE IF NOT EXISTS files (folder TEXT NOT NULL, name TEXT NOT NULL, PRIMARY KEY (folder, name)) WITHOUT ROWID;";

// Sorts below any character a name holds, so ordering by folder lists a folder, then everything under it, then its next sibling, as the disk walk does.
pub(super) const SEP: char = '\u{1}';
pub(super) const AFTER_SEP: char = '\u{2}';

pub fn folder_key(parts: &[String]) -> String {
    parts.join(&SEP.to_string())
}

pub fn folder_parts(key: &str) -> Vec<String> {
    key.split(SEP).map(str::to_string).collect()
}

// Subtrees to drop, folders whose own files are listed again, and the rows to write.
#[derive(Default)]
pub struct FilesChange {
    pub dropped: Vec<String>,
    pub listed: Vec<String>,
    pub rows: Vec<(String, String)>,
}

impl FilesChange {
    pub fn is_empty(&self) -> bool {
        self.dropped.is_empty() && self.listed.is_empty() && self.rows.is_empty()
    }
}

// "key\u{1}" up to "key\u{2}" is exactly what lies under the folder, so the primary key serves it.
fn under(key: &str) -> (String, String) {
    (format!("{key}{SEP}"), format!("{key}{AFTER_SEP}"))
}

impl Store {
    pub fn has_files(&self) -> R<bool> {
        self.conn
            .query_row("SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'files')", [], |r| r.get(0))
            .map_err(|e| db_err("search ant.db", &self.path, &e))
    }

    pub fn replace_files(&mut self, rows: &[(String, String)]) -> R<()> {
        let path = self.path.clone();
        let fail = |e: rusqlite::Error| db_err("write ant.db", &path, &e);
        let tx = self.conn.transaction().map_err(fail)?;
        tx.execute_batch(TABLE).map_err(fail)?;
        tx.execute("DELETE FROM files", []).map_err(fail)?;
        {
            let mut insert = tx.prepare("INSERT OR IGNORE INTO files (folder, name) VALUES (?1, ?2)").map_err(fail)?;
            for (folder, name) in rows {
                insert.execute(params![folder, name]).map_err(fail)?;
            }
        }
        tx.commit().map_err(fail)
    }

    // Drops whole subtrees, then the own files of the listed folders, then writes the rows, in one transaction.
    pub fn change_files(&mut self, change: &FilesChange) -> R<()> {
        let path = self.path.clone();
        let fail = |e: rusqlite::Error| db_err("write ant.db", &path, &e);
        let tx = self.conn.transaction().map_err(fail)?;
        {
            let mut drop = tx.prepare("DELETE FROM files WHERE folder = ?1 OR (folder >= ?2 AND folder < ?3)").map_err(fail)?;
            for key in &change.dropped {
                let (from, to) = under(key);
                drop.execute(params![key, from, to]).map_err(fail)?;
            }
            let mut relist = tx.prepare("DELETE FROM files WHERE folder = ?1 AND name <> ''").map_err(fail)?;
            for key in &change.listed {
                relist.execute([key]).map_err(fail)?;
            }
            let mut insert = tx.prepare("INSERT OR IGNORE INTO files (folder, name) VALUES (?1, ?2)").map_err(fail)?;
            for (folder, name) in &change.rows {
                insert.execute(params![folder, name]).map_err(fail)?;
            }
        }
        tx.commit().map_err(fail)
    }

    // Whether the folder is known, and its files as stored, sorted as the disk listing sorts them.
    pub fn folder_files(&self, key: &str) -> R<(bool, Vec<String>)> {
        let fail = |e: rusqlite::Error| db_err("search ant.db", &self.path, &e);
        let mut stmt = self.conn.prepare_cached("SELECT name FROM files WHERE folder = ?1 ORDER BY name").map_err(fail)?;
        let names = stmt.query_map([key], |r| r.get::<_, String>(0)).map_err(fail)?.collect::<rusqlite::Result<Vec<_>>>().map_err(fail)?;
        let known = names.first().is_some_and(String::is_empty);
        Ok((known, names.into_iter().skip(usize::from(known)).collect()))
    }

    // The known folders right inside `key`; the empty key is the storage root.
    pub fn child_folders(&self, key: &str) -> R<Vec<String>> {
        let fail = |e: rusqlite::Error| db_err("search ant.db", &self.path, &e);
        let (from, to) = under(key);
        let prefix = if key.is_empty() { String::new() } else { from.clone() };
        let folders: Vec<String> = if key.is_empty() {
            let mut stmt = self.conn.prepare_cached("SELECT folder FROM files WHERE name = ''").map_err(fail)?;
            let rows = stmt.query_map([], |r| r.get(0)).map_err(fail)?;
            rows.collect::<rusqlite::Result<_>>().map_err(fail)?
        } else {
            let mut stmt = self.conn.prepare_cached("SELECT folder FROM files WHERE name = '' AND folder >= ?1 AND folder < ?2").map_err(fail)?;
            let rows = stmt.query_map([&from, &to], |r| r.get(0)).map_err(fail)?;
            rows.collect::<rusqlite::Result<_>>().map_err(fail)?
        };
        Ok(folders.iter().filter_map(|folder| folder.strip_prefix(prefix.as_str())).filter(|rest| !rest.contains(SEP)).map(str::to_string).collect())
    }

    pub fn holds_folder(&self, key: &str) -> R<bool> {
        let (from, to) = under(key);
        let found: Option<i64> = self
            .conn
            .query_row("SELECT 1 FROM files WHERE folder = ?1 OR (folder >= ?2 AND folder < ?3) LIMIT 1", params![key, from, to], |r| r.get(0))
            .optional()
            .map_err(|e| db_err("search ant.db", &self.path, &e))?;
        Ok(found.is_some())
    }

    // Rows come in the walk's order, read one at a time so the caller can stop once it has enough; LIKE only narrows, the caller decides.
    pub fn each_file(&self, words: &[String], mut on_file: impl FnMut(&str, &str) -> R<bool>) -> R<()> {
        let fail = |e: rusqlite::Error| db_err("search ant.db", &self.path, &e);
        let mut sql = String::from("SELECT folder, name FROM files WHERE name <> ''");
        for _ in words {
            sql.push_str(" AND name LIKE ? ESCAPE '\\'");
        }
        sql.push_str(" ORDER BY folder, name");
        let mut stmt = self.conn.prepare(&sql).map_err(fail)?;
        let mut rows = stmt.query(params_from_iter(words.iter().map(|w| format!("%{}%", like_escape(w))))).map_err(fail)?;
        while let Some(row) = rows.next().map_err(fail)? {
            let (folder, name): (String, String) = (row.get(0).map_err(fail)?, row.get(1).map_err(fail)?);
            if on_file(&folder, &name)? {
                break;
            }
        }
        Ok(())
    }
}
