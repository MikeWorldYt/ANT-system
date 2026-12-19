// suggest_worknode_parent and add_worknode's owner, against throwaway storages with owners, dates and a dictionary.
use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use super::gate::Gate;
use super::placement::{rank, Signals, UNKNOWN};
use super::tests::{call, exchange, ok, request, server};
use super::Server;
use crate::domain::model::Copies;
use crate::services::automations::dictionary::{self, Spec};
use crate::services::snapshot::snapshot;
use crate::services::tree::tree_node::{build_tree, fill_children, TreeNode};
use crate::services::tree::tree_store;
use crate::test_support::{names, rel, storage, work, TempDir};

const YAML: &str = "100.ACADEMIC:
  type: NODE-L1
  01.School:
    type: NODE-L2
    PJ.001_Essay: {type: WKB-L3}
  02.Bio:
    type: NODE-L2
200.WORK:
  type: NODE-L1
  01.Clients:
    type: NODE-L2
    PJ.001_Site: {type: WKB-L3}
    PJ.002_Logo: {type: WKB-L3}
";

fn info(root: &Path, folder: &str, json: &str) {
    fs::create_dir_all(root.join(folder).join(".ant")).unwrap();
    fs::write(root.join(folder).join(".ant/info.json"), json).unwrap();
}

fn academic_work(tag: &str) -> TempDir {
    let dir = storage(tag, &["100.ACADEMIC/01.School/PJ.001_Essay", "100.ACADEMIC/02.Bio", "200.WORK/01.Clients/PJ.001_Site", "200.WORK/01.Clients/PJ.002_Logo"], YAML);
    info(dir.path(), "100.ACADEMIC/01.School/PJ.001_Essay", r#"{"owner": "unknown", "created": "26-11-01", "tags": ["essays"]}"#);
    info(dir.path(), "200.WORK/01.Clients/PJ.001_Site", r#"{"owner": "Ana", "created": "26-12-10"}"#);
    info(dir.path(), "200.WORK/01.Clients/PJ.002_Logo", r#"{"owner": ["Ana", "Bo Studio"], "created": "26-12-01"}"#);
    snapshot(dir.path(), Copies::Tail).unwrap();
    dir
}

// No window answers in the tests, whatever Folder Manager runs on the machine.
fn reader(root: &Path) -> Server {
    let mut s = server(root);
    s.bridge = Err("no window in the tests".to_string());
    s
}

fn suggest(s: &Server, name: &str, hint: &str) -> Value {
    ok(&call(s, "suggest_worknode_parent", json!({ "name": name, "hint": hint })))
}

fn first(found: &Value) -> Value {
    found["candidates"][0]["relParts"].clone()
}

fn nodes(root: &Path) -> Vec<TreeNode> {
    let data = tree_store::load(root).unwrap();
    let mut tree = build_tree(root, &data, false).unwrap();
    fill_children(root, &data, &mut tree.nodes).unwrap();
    tree.nodes
}

#[test]
fn the_tool_is_listed_read_only_and_needs_a_name() {
    let dir = work("place-list");
    let replies = exchange(&reader(dir.path()), request(1, "tools/list", json!({})).as_bytes());
    let tool = replies[0]["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == "suggest_worknode_parent").unwrap().clone();
    assert_eq!(tool["annotations"]["readOnlyHint"], true);
    assert_eq!(tool["inputSchema"]["required"], json!(["name"]));
    assert_eq!(call(&reader(dir.path()), "suggest_worknode_parent", json!({ "name": "  " })), Value::Null);
    assert_eq!(call(&reader(dir.path()), "suggest_worknode_parent", json!({ "hint": "school" })), Value::Null);
}

#[test]
fn a_hint_naming_a_node_puts_it_first_and_changes_nothing() {
    let dir = academic_work("place-name");
    let before = names(&dir.path().join("100.ACADEMIC/01.School"));
    let found = suggest(&reader(dir.path()), "Fireball", "school project");
    assert_eq!(first(&found), json!(["100.ACADEMIC", "01.School"]), "{found}");
    assert!(found["candidates"][0]["reason"].as_str().unwrap().contains("its name matches \"school\""), "{found}");
    assert!(found["candidates"].as_array().unwrap().len() <= 3);
    assert_eq!((found["owner"].clone(), found["owners"].clone()), (json!(UNKNOWN), json!([])));
    assert_eq!(found["knownOwners"], json!(["Ana", "Bo Studio"]));
    assert_eq!(names(&dir.path().join("100.ACADEMIC/01.School")), before);
}

#[test]
fn a_dictionary_term_in_another_language_leads_to_its_node() {
    let dir = academic_work("place-dict");
    let entry = Spec { folder: "NODE.School".to_string(), term: vec!["escolar".to_string()], ..Spec::default() };
    dictionary::write(dir.path(), &rel(&["100.ACADEMIC"]), &[entry]).unwrap();
    let found = suggest(&reader(dir.path()), "Fireball", "proyecto escolar");
    assert_eq!(first(&found), json!(["100.ACADEMIC", "01.School"]), "{found}");
    assert!(found["candidates"][0]["reason"].as_str().unwrap().contains("dictionary"), "{found}");
}

#[test]
fn a_hint_naming_a_known_owner_suggests_them_and_where_their_work_lives() {
    let dir = academic_work("place-owner");
    let s = reader(dir.path());
    let found = suggest(&s, "Fireball", "for ana");
    assert_eq!(first(&found), json!(["200.WORK", "01.Clients"]), "{found}");
    assert_eq!((found["owner"].clone(), found["owners"][0]["worknodes"].clone()), (json!("Ana"), json!(2)));
    let partly = suggest(&s, "Fireball", "the studio");
    assert_eq!(partly["owner"], "Bo Studio");
    assert!(partly["owners"][0]["reason"].as_str().unwrap().contains("partly"), "{partly}");
    assert_eq!(suggest(&s, "Fireball", "for zed")["owner"], UNKNOWN);
}

#[test]
fn tags_the_latest_worknodes_and_the_open_folder_rank_places_without_a_name_match() {
    let dir = academic_work("place-signals");
    let tree = nodes(dir.path());
    let quiet = |tagged, open| rank(dir.path(), &tree, "Fireball", "essays", Signals { tagged, open, warnings: Vec::new() });
    let tagged = quiet(vec![("essays".to_string(), vec![rel(&["100.ACADEMIC", "01.School", "PJ.001_Essay"])])], None);
    assert_eq!(tagged.candidates[0].rel_parts, rel(&["100.ACADEMIC", "01.School"]));
    assert!(tagged.candidates[0].reason.contains("tagged"), "{:?}", tagged.candidates);
    let recent = rank(dir.path(), &tree, "Fireball", "", Signals { tagged: Vec::new(), open: None, warnings: Vec::new() });
    assert_eq!(recent.candidates[0].rel_parts, rel(&["200.WORK", "01.Clients"]), "{:?}", recent.candidates);
    let open = quiet(Vec::new(), Some(rel(&["100.ACADEMIC", "02.Bio"])));
    assert_eq!(open.candidates[0].rel_parts, rel(&["100.ACADEMIC", "02.Bio"]), "{:?}", open.candidates);
    assert!(open.candidates[0].reason.contains("open in the window"));
}

#[test]
fn only_nodes_that_take_worknodes_are_offered_and_a_taken_name_warns() {
    let dir = academic_work("place-rules");
    let found = suggest(&reader(dir.path()), "essay", "essay school");
    for candidate in found["candidates"].as_array().unwrap() {
        let path = candidate["path"].as_str().unwrap();
        assert!(!path.contains("PJ.") && !path.starts_with("999."), "{found}");
    }
    assert!(found["warnings"].to_string().contains("already holds a worknode named"), "{found}");
    let empty = storage("place-empty", &[], "{}");
    let none = suggest(&reader(empty.path()), "Fireball", "school");
    assert_eq!((none["candidates"].clone(), none["owner"].clone()), (json!([]), json!(UNKNOWN)));
    assert!(none["warnings"].to_string().contains("ask the user"), "{none}");
}

#[test]
fn add_worknode_sets_the_owner_in_the_same_call_and_add_node_refuses_one() {
    let dir = work("place-add-owner");
    let mut s = reader(dir.path());
    s.gate = Gate::Open;
    let added = ok(&call(&s, "add_worknode", json!({ "parent": ["100.WORK", "02.B"], "name": "video", "owner": "Ana, Bo" })));
    assert!(added["changed"].as_str().unwrap().contains("for \"Ana, Bo\""), "{added}");
    let text = fs::read_to_string(dir.path().join("100.WORK/02.B/PJ.001_Video/.ant/info.json")).unwrap();
    assert!(text.contains("\"owner\": [\"Ana\", \"Bo\"]"), "{text}");
    ok(&call(&s, "add_worknode", json!({ "parent": ["100.WORK", "02.B"], "name": "clip" })));
    let text = fs::read_to_string(dir.path().join("100.WORK/02.B/PJ.002_Clip/.ant/info.json")).unwrap();
    assert!(text.contains("\"owner\": \"unknown\""), "{text}");
    assert_eq!(call(&s, "add_node", json!({ "parent": ["100.WORK"], "name": "area", "owner": "Ana" })), Value::Null);
}
