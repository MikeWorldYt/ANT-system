// Flattens every node and its info.json fields into the db so searches never touch the folders.
use std::path::Path;

use serde_yaml::Mapping;

use crate::infra::storage::db::{tree_cache, Doc};
use crate::domain::error::R;
use crate::domain::search::canonical_key;
use crate::services::tree::depth;
use crate::services::tree::tree_node::{build_children, fill_children, TreeNode};

pub fn rebuild(root: &Path, data: &Mapping) -> R<()> {
    let mut nodes = build_children(root, data, &[])?;
    fill_children(root, data, &mut nodes)?;
    rebuild_from_nodes(root, &nodes)
}

// Takes a tree built with fill_children, which reaches the same depth the search covers.
pub fn rebuild_from_nodes(root: &Path, nodes: &[TreeNode]) -> R<()> {
    let mut docs = Vec::new();
    collect(nodes, depth::limit(root)?, &mut docs);
    tree_cache::write_beside(root, |store| store.replace_fields(&docs))
}

// Drops every path with its subtree, then indexes the filled subtrees of the ones that still exist.
pub fn update_paths(root: &Path, subtrees: &[&TreeNode], paths: &[Vec<String>]) -> R<()> {
    let mut docs = Vec::new();
    let limit = depth::limit(root)?;
    for node in subtrees {
        collect(std::slice::from_ref(*node), limit, &mut docs);
    }
    // The storage root is not a node, so it has no rows to drop; an empty prefix would match them all.
    let prefixes: Vec<String> = paths.iter().filter(|p| !p.is_empty()).map(|p| p.join("/")).collect();
    tree_cache::write_beside(root, |store| store.update_paths(&prefixes, &docs))
}

fn collect(nodes: &[TreeNode], limit: usize, docs: &mut Vec<Doc>) {
    for node in nodes {
        // Files are shown from disk only, and folders past the limit that the database does not track are only browsed.
        if node.reserved || node.file || (node.depth >= limit && !node.in_yaml && !node.ghost) {
            continue;
        }
        let mut fields = vec![("name".to_string(), node.name.clone())];
        if let Some(t) = &node.node_type {
            fields.push(("type".to_string(), t.raw.clone()));
        }
        if let Some(status) = &node.status_raw {
            fields.push(("status".to_string(), status.clone()));
        }
        // info.json comes last so its keys win over the tree ones of the same name.
        for field in node.info.iter().flat_map(|i| &i.fields) {
            fields.push((canonical_key(&field.key), field.value.clone()));
        }
        docs.push(Doc { path: node.rel_parts.join("/"), fields });
        if let Some(kids) = &node.children {
            collect(kids, limit, docs);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::domain::search::parse_query;
    use crate::infra::storage::db::Store;
    use crate::test_support::TempDir;

    fn storage() -> TempDir {
        let dir = TempDir::new("search-index");
        dir.mkdir("200.WORK/PJ.001_Fabi-web/.ant");
        dir.mkdir("200.WORK/PJ.002_Other");
        dir.mkdir("300.HOME/PJ.003_Mine/.ant");
        fs::write(dir.path().join("200.WORK/PJ.001_Fabi-web/.ant/info.json"), r#"{"owner": "Mike", "status": "hold"}"#).unwrap();
        fs::write(dir.path().join("300.HOME/PJ.003_Mine/.ant/info.json"), r#"{"holder": "Ana"}"#).unwrap();
        dir
    }

    const YAML: &str = "200.WORK:\n  type: NODE-L1\n  PJ.001_Fabi-web: {type: WKB-L2, status: in-progress}\n  PJ.002_Other: {type: WKB-L2, status: in-progress}\n\
        300.HOME:\n  type: NODE-L1\n  PJ.003_Mine: {type: WKB-L2, status: done}\n";

    fn run(dir: &TempDir, query: &str) -> Vec<String> {
        let store = Store::open_or_create(dir.path()).unwrap();
        store.search(&parse_query(query)).unwrap().iter().map(|p| p.join("/")).collect()
    }

    #[test]
    fn filters_by_scope_holder_and_status() {
        let dir = storage();
        let data: Mapping = serde_yaml::from_str(YAML).unwrap();
        rebuild(dir.path(), &data).unwrap();
        assert_eq!(run(&dir, "in:200.WORK client:Mike"), ["200.WORK/PJ.001_Fabi-web"]);
        assert_eq!(run(&dir, "client:ana"), ["300.HOME/PJ.003_Mine"]);
        assert_eq!(run(&dir, "in:200.WORK status: in-progress"), ["200.WORK/PJ.002_Other"]);
        assert_eq!(run(&dir, "in:200.WORK status:hold"), ["200.WORK/PJ.001_Fabi-web"]);
        assert_eq!(run(&dir, "other"), ["200.WORK/PJ.002_Other"]);
        assert_eq!(run(&dir, "in:work client:mike"), ["200.WORK/PJ.001_Fabi-web"]);
        assert_eq!(run(&dir, "in:WORK other"), ["200.WORK/PJ.002_Other"]);
        assert_eq!(run(&dir, "in:200.WORK/PJ.002_Other"), ["200.WORK/PJ.002_Other"]);
        assert!(run(&dir, "in:HOME client:mike").is_empty());
        assert_eq!(run(&dir, "in:ho client:ana"), ["300.HOME/PJ.003_Mine"]);
        assert_eq!(run(&dir, "in:20 client:mike"), ["200.WORK/PJ.001_Fabi-web"]);
        assert_eq!(run(&dir, "in:/200.WORK status:=hold"), ["200.WORK/PJ.001_Fabi-web"]);
        assert!(run(&dir, "status:=hol").is_empty());
        assert_eq!(run(&dir, "in:/200.WORK/PJ.002_Other"), ["200.WORK/PJ.002_Other"]);
        assert!(run(&dir, "in:/300 client:mike").is_empty());
    }

    #[test]
    fn suggestions_complete_folders_and_values() {
        let dir = storage();
        let data: Mapping = serde_yaml::from_str(YAML).unwrap();
        rebuild(dir.path(), &data).unwrap();
        let store = Store::open_or_create(dir.path()).unwrap();
        let folders = store.suggest("in", "wo", None).unwrap();
        assert_eq!(folders.first().map(|s| (s.value.as_str(), s.label.as_str())), Some(("200.WORK", "200.WORK")));
        let nested = store.suggest("in", "PJ.002", None).unwrap();
        assert_eq!(nested.first().map(|s| (s.value.as_str(), s.hint.as_str())), Some(("200.WORK/PJ.002_Other", "200.WORK")));
        let owners: Vec<String> = store.suggest("owner", "", None).unwrap().into_iter().map(|s| s.value).collect();
        assert_eq!(owners, ["Ana", "Mike"]);
    }

    #[test]
    fn tags_are_filtered_whole_or_by_part_and_suggested_one_by_one() {
        let dir = storage();
        fs::write(dir.path().join("200.WORK/PJ.001_Fabi-web/.ant/info.json"), r#"{"tags": ["plans", "california"]}"#).unwrap();
        fs::write(dir.path().join("300.HOME/PJ.003_Mine/.ant/info.json"), r#"{"tags": ["plan-b"]}"#).unwrap();
        let data: Mapping = serde_yaml::from_str(YAML).unwrap();
        rebuild(dir.path(), &data).unwrap();
        assert_eq!(run(&dir, "tag:=california"), ["200.WORK/PJ.001_Fabi-web"]);
        assert!(run(&dir, "tag:=plan").is_empty());
        assert_eq!(run(&dir, "tags:plan"), ["200.WORK/PJ.001_Fabi-web", "300.HOME/PJ.003_Mine"]);
        let store = Store::open_or_create(dir.path()).unwrap();
        let tags: Vec<String> = store.suggest("tag", "pl", None).unwrap().into_iter().map(|s| s.value).collect();
        assert_eq!(tags, ["plan-b", "plans"]);
    }

    #[test]
    fn owners_are_filtered_whole_or_by_part_and_suggested_one_by_one() {
        let dir = storage();
        fs::write(dir.path().join("200.WORK/PJ.001_Fabi-web/.ant/info.json"), r#"{"owner": ["Mike", "Zed"]}"#).unwrap();
        let data: Mapping = serde_yaml::from_str(YAML).unwrap();
        rebuild(dir.path(), &data).unwrap();
        assert_eq!(run(&dir, "owner:=zed"), ["200.WORK/PJ.001_Fabi-web"]);
        assert_eq!(run(&dir, "client:=Mike"), ["200.WORK/PJ.001_Fabi-web"]);
        assert_eq!(run(&dir, "holder:=Ana"), ["300.HOME/PJ.003_Mine"]);
        assert!(run(&dir, "owner:=ze").is_empty());
        let store = Store::open_or_create(dir.path()).unwrap();
        let owners = |prefix: &str| -> Vec<String> { store.suggest("owner", prefix, None).unwrap().into_iter().map(|s| s.value).collect() };
        assert_eq!(owners(""), ["Ana", "Mike", "Zed"]);
        assert_eq!(owners("z"), ["Zed"]);
    }

    #[test]
    fn an_emptied_index_is_refilled_even_when_the_digest_matches() {
        let dir = storage();
        let data: Mapping = serde_yaml::from_str(YAML).unwrap();
        rebuild(dir.path(), &data).unwrap();
        rusqlite::Connection::open(crate::infra::storage::db::db_path(dir.path())).unwrap().execute("DELETE FROM node_fields", []).unwrap();
        assert!(Store::open_or_create(dir.path()).unwrap().fields_empty().unwrap());
        rebuild(dir.path(), &data).unwrap();
        assert!(!Store::open_or_create(dir.path()).unwrap().fields_empty().unwrap());
        assert_eq!(run(&dir, "other"), ["200.WORK/PJ.002_Other"]);
    }

    #[test]
    fn a_changed_info_file_is_picked_up_by_the_next_rebuild() {
        let dir = storage();
        let data: Mapping = serde_yaml::from_str(YAML).unwrap();
        rebuild(dir.path(), &data).unwrap();
        fs::write(dir.path().join("200.WORK/PJ.001_Fabi-web/.ant/info.json"), r#"{"holder": "Zed"}"#).unwrap();
        rebuild(dir.path(), &data).unwrap();
        assert!(run(&dir, "client:Mike").is_empty());
        assert_eq!(run(&dir, "client:Zed"), ["200.WORK/PJ.001_Fabi-web"]);
    }

    #[test]
    fn a_hidden_node_and_everything_under_it_leave_the_index_and_its_suggestions_and_return_when_shown() {
        let yaml = "200.WORK:\n  type: NODE-L1\n  Open: {type: NODE-L2}\n  Secret:\n    type: NODE-L2\n    Deep: {type: NODE-L3}\n";
        let dir = crate::test_support::storage("search-hidden", &["200.WORK/Open", "200.WORK/Secret/Deep"], yaml);
        rebuild(dir.path(), &crate::services::tree::tree_store::load(dir.path()).unwrap()).unwrap();
        assert_eq!(run(&dir, "deep"), ["200.WORK/Secret/Deep"]);
        let suggested = |prefix: &str| -> Vec<String> { Store::open_or_create(dir.path()).unwrap().suggest("in", prefix, None).unwrap().into_iter().map(|s| s.value).collect() };
        assert_eq!(suggested("dee"), ["200.WORK/Secret/Deep"]);
        let secret = crate::test_support::rel(&["200.WORK", "Secret"]);
        crate::services::edit::search_indexed(dir.path(), |root| crate::services::mutations::set_hidden(root, &secret, true, false)).unwrap();
        for word in ["deep", "secret"] {
            assert!(run(&dir, word).is_empty(), "{word}");
        }
        assert!(suggested("dee").is_empty() && suggested("sec").is_empty());
        assert_eq!(run(&dir, "open"), ["200.WORK/Open"]);
        // A full rebuild from the stored tree keeps them out as well.
        rebuild(dir.path(), &crate::services::tree::tree_store::load(dir.path()).unwrap()).unwrap();
        assert!(run(&dir, "deep").is_empty() && suggested("dee").is_empty());
        crate::services::edit::search_indexed(dir.path(), |root| crate::services::mutations::set_hidden(root, &secret, false, false)).unwrap();
        assert_eq!(run(&dir, "deep"), ["200.WORK/Secret/Deep"]);
        assert_eq!(suggested("dee"), ["200.WORK/Secret/Deep"]);
    }
}
