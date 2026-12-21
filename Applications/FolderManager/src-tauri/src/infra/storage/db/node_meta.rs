// Per-folder metadata (date, breadcrumb, holder, extras) kept as rows instead of being packed into folder names.
// Added beside the other tables like files; disk stays the source of truth and rows of vanished folders are ghosts.
use std::collections::HashMap;

use rusqlite::{params, OptionalExtension};

use super::files::{AFTER_SEP, SEP};
use super::{db_err, Store};
use crate::domain::error::R;

pub(super) const TABLE: &str = "CREATE TABLE IF NOT EXISTS node_meta (folder TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY (folder, key)) WITHOUT ROWID;";

impl Store {
    pub fn node_meta(&self, folder: &str) -> R<HashMap<String, String>> {
        let fail = |e: rusqlite::Error| db_err("read ant.db", &self.path, &e);
        let mut stmt = self.conn.prepare("SELECT key, value FROM node_meta WHERE folder = ?1").map_err(fail)?;
        let rows = stmt.query_map([folder], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(fail)?;
        rows.map(|r| r.map_err(fail)).collect()
    }

    pub fn node_meta_value(&self, folder: &str, key: &str) -> R<Option<String>> {
        self.conn
            .query_row("SELECT value FROM node_meta WHERE folder = ?1 AND key = ?2", params![folder, key], |r| r.get(0))
            .optional()
            .map_err(|e| db_err("read ant.db", &self.path, &e))
    }

    // A None value deletes the key; all changes land in one transaction.
    pub fn set_node_meta(&mut self, folder: &str, changes: &[(&str, Option<&str>)]) -> R<()> {
        let path = self.path.clone();
        let fail = |e: rusqlite::Error| db_err("write ant.db", &path, &e);
        let tx = self.conn.transaction().map_err(fail)?;
        for (key, value) in changes {
            match value {
                Some(v) => tx.execute("INSERT OR REPLACE INTO node_meta (folder, key, value) VALUES (?1, ?2, ?3)", params![folder, key, v]),
                None => tx.execute("DELETE FROM node_meta WHERE folder = ?1 AND key = ?2", params![folder, key]),
            }
            .map_err(fail)?;
        }
        tx.commit().map_err(fail)
    }

    // Meta of every direct child of the parent key, keyed by child folder key.
    pub fn level_node_meta(&self, parent: &str) -> R<HashMap<String, HashMap<String, String>>> {
        let fail = |e: rusqlite::Error| db_err("read ant.db", &self.path, &e);
        let (from, to) = (format!("{parent}{SEP}"), format!("{parent}{AFTER_SEP}"));
        let mut stmt = self.conn.prepare("SELECT folder, key, value FROM node_meta WHERE folder >= ?1 AND folder < ?2").map_err(fail)?;
        let rows = stmt.query_map([&from, &to], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).map_err(fail)?;
        let mut out: HashMap<String, HashMap<String, String>> = HashMap::new();
        for row in rows {
            let (folder, key, value) = row.map_err(fail)?;
            if !folder[from.len()..].contains(SEP) {
                out.entry(folder).or_default().insert(key, value);
            }
        }
        Ok(out)
    }

    pub fn drop_node_meta(&mut self, folder: &str) -> R<()> {
        let (from, to) = (format!("{folder}{SEP}"), format!("{folder}{AFTER_SEP}"));
        self.conn
            .execute("DELETE FROM node_meta WHERE folder = ?1 OR (folder >= ?2 AND folder < ?3)", params![folder, from, to])
            .map(|_| ())
            .map_err(|e| db_err("write ant.db", &self.path, &e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn meta_round_trips_overwrites_and_deletes() {
        let dir = TempDir::new("node-meta");
        let mut store = Store::open_or_create(dir.path()).unwrap();
        store.set_node_meta("A", &[("date", Some("2026-01-02")), ("holder", Some("ana"))]).unwrap();
        store.set_node_meta("A", &[("holder", None), ("date", Some("2026-02-03"))]).unwrap();
        let meta = store.node_meta("A").unwrap();
        assert_eq!(meta.len(), 1);
        assert_eq!(store.node_meta_value("A", "date").unwrap().as_deref(), Some("2026-02-03"));
        assert_eq!(store.node_meta_value("A", "holder").unwrap(), None);
    }

    #[test]
    fn level_read_returns_direct_children_only_and_drop_removes_the_subtree() {
        let dir = TempDir::new("node-meta");
        let mut store = Store::open_or_create(dir.path()).unwrap();
        let (a, b, deep) = (format!("P{SEP}A"), format!("P{SEP}B"), format!("P{SEP}A{SEP}X"));
        for key in [&a, &b, &deep, &"Q".to_string()] {
            store.set_node_meta(key, &[("date", Some("d"))]).unwrap();
        }
        let level = store.level_node_meta("P").unwrap();
        assert_eq!(level.len(), 2);
        assert!(level.contains_key(&a) && level.contains_key(&b));
        store.drop_node_meta(&a).unwrap();
        assert!(store.node_meta(&deep).unwrap().is_empty());
        assert_eq!(store.node_meta("Q").unwrap().len(), 1);
    }
}
