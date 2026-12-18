// The search index: per-node fields, the filtered search over them and typing suggestions.
use rusqlite::{params, OptionalExtension, Transaction};

use super::{db_err, hash, Store};
use crate::domain::error::R;
use crate::domain::search::{is_list_key, Query, LIST_SEPARATOR};

const FIELDS_HASH: &str = "fields_hash";

#[derive(Debug, serde::Serialize)]
pub struct Suggestion {
    pub value: String,
    pub label: String,
    pub hint: String,
}

// One node as the search sees it: its path and every field a query can filter on.
pub struct Doc {
    pub path: String,
    pub fields: Vec<(String, String)>,
}

fn insert_fields(tx: &Transaction, docs: &[Doc]) -> rusqlite::Result<()> {
    let mut insert = tx.prepare("INSERT OR REPLACE INTO node_fields (path, key, value) VALUES (?1, ?2, ?3)")?;
    for doc in docs {
        for (key, value) in &doc.fields {
            insert.execute(params![doc.path, key, value])?;
        }
    }
    Ok(())
}

impl Store {
    // Skips the write when nothing changed, so a window-focus refresh costs one read of the info files.
    pub fn replace_fields(&mut self, docs: &[Doc]) -> R<()> {
        let digest = hash(&docs.iter().flat_map(|d| d.fields.iter().map(move |(k, v)| format!("{}\u{1f}{k}\u{1f}{v}\n", d.path))).collect::<String>());
        let path = self.path.clone();
        let fail = |e: rusqlite::Error| db_err("write ant.db", &path, &e);
        let current: Option<String> =
            self.conn.query_row("SELECT value FROM meta WHERE key = ?1", [FIELDS_HASH], |r| r.get(0)).optional().map_err(fail)?;
        // A matching digest over an empty table is a failed earlier write, so it must not skip.
        if current.as_deref() == Some(digest.as_str()) && (docs.is_empty() || !self.fields_empty()?) {
            return Ok(());
        }
        let tx = self.conn.transaction().map_err(fail)?;
        tx.execute("DELETE FROM node_fields", []).map_err(fail)?;
        insert_fields(&tx, docs).map_err(fail)?;
        tx.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)", params![FIELDS_HASH, digest]).map_err(fail)?;
        tx.commit().map_err(fail)
    }

    pub fn fields_empty(&self) -> R<bool> {
        let fail = |e: rusqlite::Error| db_err("search ant.db", &self.path, &e);
        let found: Option<i64> = self.conn.query_row("SELECT 1 FROM node_fields LIMIT 1", [], |r| r.get(0)).optional().map_err(fail)?;
        Ok(found.is_none())
    }

    // Drops each prefix path with everything under it, then writes the docs, in one transaction.
    pub fn update_paths(&mut self, prefixes: &[String], docs: &[Doc]) -> R<()> {
        let path = self.path.clone();
        let fail = |e: rusqlite::Error| db_err("write ant.db", &path, &e);
        let tx = self.conn.transaction().map_err(fail)?;
        {
            // "p/" up to "p0" is exactly what lies under p, as '0' sorts right after '/', so the primary key serves it.
            let mut drop = tx
                .prepare("DELETE FROM node_fields WHERE path = ?1 OR (path >= ?1 || '/' AND path < ?1 || '0')")
                .map_err(fail)?;
            for prefix in prefixes {
                drop.execute([prefix]).map_err(fail)?;
            }
        }
        insert_fields(&tx, docs).map_err(fail)?;
        // The stored digest no longer describes the rows, so the next full rebuild must not skip its write.
        tx.execute("DELETE FROM meta WHERE key = ?1", [FIELDS_HASH]).map_err(fail)?;
        tx.commit().map_err(fail)
    }

    #[cfg(test)]
    pub fn field_rows(&self) -> R<Vec<(String, String, String)>> {
        let fail = |e: rusqlite::Error| db_err("search ant.db", &self.path, &e);
        let mut stmt = self.conn.prepare("SELECT path, key, value FROM node_fields ORDER BY path, key").map_err(fail)?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(fail)?;
        rows.map(|r| r.map_err(fail)).collect()
    }

    // Filters are substring matches, case-insensitive for ASCII; the scope is a path prefix.
    pub fn search(&self, query: &Query) -> R<Vec<Vec<String>>> {
        // The index holds no sizes or dates, so those searches come from the disk walk alone.
        if query.wants_files_only() || query.extra.has_dates() {
            return Ok(Vec::new());
        }
        let mut sql = String::from("SELECT path FROM node_fields WHERE key = 'name'");
        let mut args: Vec<String> = Vec::new();
        if let Some(scope) = &query.scope {
            // A leading slash marks a scope picked from the suggestions: that exact path and what is under it.
            let exact = scope.starts_with('/');
            let scope = like_escape(scope.trim_matches('/'));
            if exact || scope.contains('/') {
                sql.push_str(" AND (path LIKE ? ESCAPE '\\' OR path LIKE ? ESCAPE '\\')");
                args.push(scope.clone());
                args.push(format!("{scope}/%"));
            } else {
                // A bare scope starts a folder name, with or without its number: "200.WORK", "WORK", "wo" or "acade"; "400. WORK" spaces its id.
                sql.push_str(
                    " AND EXISTS (SELECT 1 FROM node_fields s WHERE s.key = 'name' AND (s.value LIKE ? ESCAPE '\\' OR s.value LIKE ? ESCAPE '\\' OR s.value LIKE ? ESCAPE '\\')\
                     AND (node_fields.path = s.path OR substr(node_fields.path, 1, length(s.path) + 1) = s.path || '/'))",
                );
                args.push(format!("{scope}%"));
                args.push(format!("%.{scope}%"));
                args.push(format!("%. {scope}%"));
            }
        }
        if let Some(base) = query.extra.type_base() {
            sql.push_str(" AND EXISTS (SELECT 1 FROM node_fields t WHERE t.path = node_fields.path AND t.key = 'type' AND (t.value = ? OR t.value LIKE ?))");
            args.push(base.to_string());
            args.push(format!("{base}-%"));
        }
        for (key, value) in &query.filters {
            let whole_item = is_list_key(key) && value.starts_with('=');
            let held = if whole_item { format!("('{LIST_SEPARATOR}' || f.value || '{LIST_SEPARATOR}')") } else { "f.value".to_string() };
            sql.push_str(&format!(" AND EXISTS (SELECT 1 FROM node_fields f WHERE f.path = node_fields.path AND f.key = ? AND {held} LIKE ? ESCAPE '\\')"));
            args.push(key.clone());
            // "=value" is a picked value and must match whole; plain text matches anywhere inside.
            args.push(match value.strip_prefix('=') {
                Some(whole) if whole_item => format!("%{LIST_SEPARATOR}{}{LIST_SEPARATOR}%", like_escape(whole)),
                Some(whole) => like_escape(whole),
                None => format!("%{}%", like_escape(value)),
            });
        }
        for word in &query.text {
            sql.push_str(" AND value LIKE ? ESCAPE '\\'");
            args.push(format!("%{}%", like_escape(word)));
        }
        sql.push_str(" ORDER BY NOT EXISTS (SELECT 1 FROM node_fields f WHERE f.path = node_fields.path AND f.key = 'favorite' AND lower(f.value) = 'true'), path");
        let fail = |e: rusqlite::Error| db_err("search ant.db", &self.path, &e);
        let mut stmt = self.conn.prepare(&sql).map_err(fail)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |r| r.get::<_, String>(0)).map_err(fail)?;
        let paths: Vec<Vec<String>> = rows.map(|r| r.map(|p| p.split('/').map(str::to_string).collect()).map_err(fail)).collect::<R<_>>()?;
        Ok(paths.into_iter().filter(|p| !query.excludes(p) && query.extra.depth_ok(query.levels(p)) && query.extra.name_ok(p.last().map_or("", String::as_str))).collect())
    }

    // Completions for `key:` while typing; `in` completes folders, any other key completes its known values.
    // Support folders and what sits in them come after the nodes, so the window shows them below a divider; `within` keeps folders below that path.
    pub fn suggest(&self, key: &str, prefix: &str, within: Option<&str>) -> R<Vec<Suggestion>> {
        let fail = |e: rusqlite::Error| db_err("search ant.db", &self.path, &e);
        let like = like_escape(prefix);
        if key == "in" {
            let scope = within.map_or_else(|| "%".to_string(), |w| format!("{}/%", like_escape(w.trim_matches('/'))));
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT path, value FROM node_fields WHERE key = 'name' AND path LIKE ?2 ESCAPE '\\' \
                     AND (value LIKE ?1 || '%' ESCAPE '\\' OR value LIKE '%.' || ?1 || '%' ESCAPE '\\' OR value LIKE '%. ' || ?1 || '%' ESCAPE '\\') \
                     ORDER BY (SELECT count(*) FROM (SELECT '/REV.' AS p UNION ALL SELECT '/RES.' UNION ALL SELECT '/TPL.' UNION ALL SELECT '/SS.' UNION ALL SELECT '/REC.') WHERE instr('/' || upper(path), p) > 0) > 0, path LIMIT 8",
                )
                .map_err(fail)?;
            let rows = stmt.query_map([&like, &scope], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(fail)?;
            return rows
                .map(|r| {
                    let (path, name) = r.map_err(fail)?;
                    let hint = path.rsplit_once('/').map(|(parent, _)| parent.replace('/', " › ")).unwrap_or_default();
                    Ok(Suggestion { value: path, label: name, hint })
                })
                .collect();
        }
        if is_list_key(key) {
            // A value holds all the tags or owners of a node, so each is offered on its own, once whatever its case.
            let mut stmt = self.conn.prepare("SELECT value FROM node_fields WHERE key = ?1 AND value LIKE '%' || ?2 || '%' ESCAPE '\\'").map_err(fail)?;
            let rows = stmt.query_map([key, like.as_str()], |r| r.get::<_, String>(0)).map_err(fail)?;
            let mut tags = std::collections::BTreeMap::new();
            for row in rows {
                for t in row.map_err(fail)?.split(LIST_SEPARATOR).filter(|t| t.to_lowercase().starts_with(&prefix.to_lowercase())) {
                    tags.entry(t.to_lowercase()).or_insert_with(|| t.to_string());
                }
            }
            return Ok(tags.into_values().take(8).map(|t| Suggestion { value: t.clone(), label: t, hint: String::new() }).collect());
        }
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT value FROM node_fields WHERE key = ?1 AND value LIKE ?2 || '%' ESCAPE '\\' ORDER BY value LIMIT 8")
            .map_err(fail)?;
        let rows = stmt.query_map([key, like.as_str()], |r| r.get::<_, String>(0)).map_err(fail)?;
        rows.map(|r| r.map(|v| Suggestion { value: v.clone(), label: v, hint: String::new() }).map_err(fail)).collect()
    }
}

pub(super) fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}
