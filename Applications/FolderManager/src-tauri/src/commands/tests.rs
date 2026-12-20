// Command-layer flows checked without a running app: index rebuilds, events, locks and the recycle hand-off.
use std::cell::RefCell;
use std::path::PathBuf;

use serde_yaml::Mapping;

use super::edit::delete_flow;
use crate::services::index::after_mutation::{with_index, with_search_index};
use super::tree::refresh_flow;
use super::update::{skip_path, skipped_for};
use super::*;
use crate::domain::search::parse_query;
use crate::domain::config::{EditableType, NewKind, WkbStatus};
use crate::services::mutations::{self, MoveDirection, Mutation};
use crate::infra::fs_safe::StorageLock;
use crate::services::index::{reindex, search_index};
use crate::infra::storage::db::Store;
use crate::test_support::{academic, rel, storage, synced_yaml, yaml};
use crate::services::tree::tree_store::get_node;
use crate::test_support::TempDir;

const TREE: &str = "100.WORK:\n  type: NODE-L1\n  01.A: {type: NODE-L2}\n  02.B: {type: NODE-L2}\n  03.Ghost: {type: NODE-L2}\n";

fn work(tag: &str) -> TempDir {
    storage(tag, &["100.WORK/01.A", "100.WORK/02.B"], TREE)
}

struct Probe {
    events: RefCell<Vec<ReviewIndexEvent>>,
    seen_yaml: RefCell<Vec<Mapping>>,
}

impl Probe {
    fn new() -> Self {
        Self { events: RefCell::new(Vec::new()), seen_yaml: RefCell::new(Vec::new()) }
    }

    fn emit(&self) -> impl Fn(&ReviewIndexEvent) -> Result<(), String> + '_ {
        |e| {
            self.events.borrow_mut().push(e.clone());
            Ok(())
        }
    }

    fn rebuild(&self, failures: &[&str]) -> impl FnOnce(&Path, &Mapping) -> Vec<String> + '_ {
        let failures: Vec<String> = failures.iter().map(|s| s.to_string()).collect();
        move |_, data| {
            self.seen_yaml.borrow_mut().push(data.clone());
            failures
        }
    }

    fn phases(&self) -> Vec<&'static str> {
        self.events.borrow().iter().map(|e| e.phase).collect()
    }
}

fn ok_recycle(staged: &Path) -> Result<(), String> {
    std::fs::remove_dir_all(staged).map_err(|e| e.to_string())
}

// These fixtures have no 998.Review, so the probe's full rebuild handles every review update.
fn no_quick(_: &[(PathBuf, PathBuf)]) -> Vec<String> {
    panic!("no 998.Review, so no quick update")
}

fn delete(
    storage: &Storage,
    probe: &Probe,
    parts: &[&str],
    ghost: bool,
    recycle: impl FnOnce(&Path) -> Result<(), String>,
) -> R<Mutation> {
    let emit = probe.emit();
    delete_flow(storage, &rel(parts), (ghost, true), &emit, no_quick, probe.rebuild(&[]), recycle)
}

#[test]
fn rename_rebuilds_with_the_new_yaml_and_merges_failures_into_warnings() {
    let dir = work("cmd-rename");
    let probe = Probe::new();
    let result = mutations::rename_node(dir.path(), &rel(&["100.WORK", "01.A"]), "Alpha");
    let emit = probe.emit();
    let m = with_index(dir.path(), result, &emit, no_quick, probe.rebuild(&["no powershell"])).unwrap();
    assert_eq!(m.warnings, ["Review index: no powershell"]);
    assert_eq!(m.select, Some(rel(&["100.WORK", "01.Alpha"])));
    assert_eq!(probe.phases(), ["started", "done"]);
    assert_eq!(probe.events.borrow()[1].failures, ["no powershell"]);
    let seen = probe.seen_yaml.borrow();
    assert!(get_node(&seen[0], &rel(&["100.WORK", "01.Alpha"])).is_some());
    assert!(get_node(&seen[0], &rel(&["100.WORK", "01.A"])).is_none());
}

#[test]
fn a_refused_mutation_neither_rebuilds_nor_emits() {
    let dir = work("cmd-refused");
    let probe = Probe::new();
    let result = mutations::rename_node(dir.path(), &rel(&["100.WORK", "03.Ghost"]), "X");
    let emit = probe.emit();
    let err = with_index(dir.path(), result, &emit, no_quick, probe.rebuild(&[])).unwrap_err();
    assert!(matches!(err, FmError::GhostNotAllowed { .. }));
    assert!(probe.events.borrow().is_empty() && probe.seen_yaml.borrow().is_empty());
}

#[test]
fn move_and_add_node_rebuild_too() {
    let dir = work("cmd-move-add");
    let probe = Probe::new();
    let emit = probe.emit();
    let moved = mutations::move_node(dir.path(), &rel(&["100.WORK", "01.A"]), MoveDirection::Down);
    with_index(dir.path(), moved, &emit, no_quick, probe.rebuild(&[])).unwrap();
    let added = mutations::add_node(dir.path(), &rel(&["100.WORK"]), NewKind::Node);
    let m = with_index(dir.path(), added, &emit, no_quick, probe.rebuild(&[])).unwrap();
    assert!(m.warnings.is_empty());
    assert_eq!(probe.phases(), ["started", "done", "started", "done"]);
    let seen = probe.seen_yaml.borrow();
    assert!(get_node(&seen[1], &rel(&["100.WORK", "04.New-Node", "REV.New-Node"])).is_some());
}

#[test]
fn a_failed_event_and_an_unreadable_db_become_warnings() {
    let dir = work("cmd-emit-fail");
    let boom = |_: &ReviewIndexEvent| Err::<(), _>("window closed".to_string());
    let m = mutations::set_node_type(dir.path(), &rel(&["100.WORK", "02.B"]), EditableType::Wkb, None);
    let m = with_index(dir.path(), m, &boom, no_quick, |_, _| Vec::new()).unwrap();
    assert_eq!(m.warnings.len(), 2, "{:?}", m.warnings);
    assert!(m.warnings[0].contains("window closed"));

    std::fs::write(crate::infra::storage::db::db_path(dir.path()), "not a database, just text that sqlite cannot open").unwrap();
    let probe = Probe::new();
    let emit = probe.emit();
    let failures = reindex(dir.path(), &emit, |_, _| panic!("no yaml, no rebuild"));
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(probe.phases(), ["started", "done"]);
}

#[test]
fn a_failed_recycle_leaves_the_folder_the_tree_and_the_index_alone() {
    let dir = work("cmd-delete-fail");
    let storage = Storage::resolve(dir.path().to_path_buf());
    let probe = Probe::new();
    let err = delete(&storage, &probe, &["100.WORK", "02.B"], false, |_| Err("bin unavailable".to_string())).unwrap_err();
    assert!(matches!(err, FmError::Io { .. }), "{err:?}");
    assert!(dir.path().join("100.WORK/02.B").is_dir());
    assert!(probe.phases().is_empty());
    assert!(get_node(&yaml(dir.path()), &rel(&["100.WORK", "02.B"])).is_some());
}

#[test]
fn delete_recycles_cleanly_and_ghost_deletes_skip_the_recycle() {
    let dir = work("cmd-delete-ok");
    let storage = Storage::resolve(dir.path().to_path_buf());
    let probe = Probe::new();
    let m = delete(&storage, &probe, &["100.WORK", "02.B"], false, ok_recycle).unwrap();
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
    let ghost = delete(&storage, &probe, &["100.WORK", "03.Ghost"], true, |_| panic!("no disk delete")).unwrap();
    assert!(ghost.warnings.is_empty());
    assert_eq!(probe.phases().len(), 4);
    let stale = delete(&storage, &probe, &["100.WORK", "01.A"], true, ok_recycle);
    assert!(matches!(stale, Err(FmError::Stale { .. })));
    assert_eq!(probe.phases().len(), 4);
}

#[test]
fn commands_release_both_locks_and_fail_without_a_storage() {
    let dir = work("cmd-locks");
    let storage = Storage::resolve(dir.path().to_path_buf());
    locked(&storage, |root| mutations::add_node(root, &rel(&["100.WORK"]), NewKind::Node)).unwrap();
    locked(&storage, |root| mutations::rename_node(root, &rel(&["100.WORK", "02.B"]), "Bee")).unwrap();
    assert!(storage.lock.try_lock().is_ok());
    assert!(StorageLock::acquire(dir.path()).is_ok());
    let none = Storage::resolve(PathBuf::from("nowhere"));
    assert!(matches!(locked(&none, |_| Ok(())), Err(FmError::StorageNotFound { .. })));
}

#[test]
fn opening_revealing_dragging_and_previewing_read_while_a_long_change_holds_both_locks() {
    let dir = work("cmd-unlocked-reads");
    let storage = Storage::resolve(dir.path().to_path_buf());
    let outside = TempDir::new("cmd-unlocked-reads-out");
    let (_guard, _lock) = (storage.guard(), StorageLock::acquire(dir.path()).unwrap());
    let (root, target, folder) = (storage.root().unwrap(), rel(&["100.WORK", "01.A"]), outside.path().to_path_buf());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let read = || -> R<PathBuf> {
            assert!(crate::services::tree::review_links::link_folder(&root, &target)?.is_none());
            let data = crate::services::tree::tree_store::load_paths(&root, std::slice::from_ref(&target))?;
            mutations::shortcut_plan(&root, &data, &target, &folder)?;
            drag_out::drag_plan(&root, &data, &target)?;
            let parent = rel(&["100.WORK"]);
            crate::services::automations::dictionary::read_text(&root, &parent)?;
            mutations::inspect_delete(&root, &target)?;
            mutations::hidden_choices(&root, &parent)?;
            mutations::support_rows(&root, &target)?;
            mutations::outcome_defaults(&root, &target)?;
            mutations::can_undo_project_sort(&root);
            crate::infra::fs_safe::resolve(&root, &target)
        };
        tx.send(read()).unwrap();
    });
    let path = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("the reads waited for a lock").unwrap();
    assert!(path.is_dir());
}

#[test]
fn refresh_syncs_new_folders_then_rebuilds_the_index() {
    let dir = work("cmd-refresh");
    dir.mkdir("100.WORK/05.Fresh");
    let probe = Probe::new();
    let emit = probe.emit();
    let tree = refresh_flow(dir.path(), &emit, probe.rebuild(&["stub"]), true).unwrap();
    assert!(tree.yaml_changed);
    assert_eq!(probe.phases(), ["started", "done"]);
    assert_eq!(probe.events.borrow()[1].failures, ["stub"]);
    assert!(get_node(&probe.seen_yaml.borrow()[0], &rel(&["100.WORK", "05.Fresh"])).is_some());
    assert!(get_node(&yaml(dir.path()), &rel(&["100.WORK", "05.Fresh"])).is_some());
}

// Every path below `dir` but the app's own .ant data, which is where the database and node ids live.
fn disk_paths(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().is_some_and(|n| n == ".ant") {
                continue;
            }
            out.push(path.strip_prefix(dir).unwrap().display().to_string());
            if std::fs::symlink_metadata(&path).unwrap().is_dir() {
                stack.push(path);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn refresh_creates_renames_and_moves_nothing_on_disk() {
    let dir = storage("cmd-refresh-disk", &["100.WORK/01.A", "100.WORK/02.B/REV.B", "100.WORK/Old05.Fresh"], TREE);
    std::fs::write(dir.path().join("100.WORK/01.A/loose.txt"), "l").unwrap();
    std::fs::write(dir.path().join("100.WORK/02.B/loose.txt"), "l").unwrap();
    let outside = TempDir::new("cmd-refresh-outside");
    std::fs::write(outside.path().join("theirs.txt"), "t").unwrap();
    #[cfg(windows)]
    {
        // `mklink` reads a forward slash as a switch, so the paths are rebuilt with native separators.
        let link: PathBuf = dir.path().join("100.WORK").join("03.Link").components().collect();
        let target: PathBuf = outside.path().components().collect();
        let out = std::process::Command::new(crate::platform::windows::system::system_tool("cmd.exe").unwrap()).args(["/C", "mklink", "/J"]).arg(&link).arg(&target).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), dir.path().join("100.WORK/03.Link")).unwrap();
    let (before, theirs) = (disk_paths(dir.path()), std::fs::read_dir(outside.path()).unwrap().count());
    let probe = Probe::new();
    let emit = probe.emit();
    refresh_flow(dir.path(), &emit, probe.rebuild(&[]), true).unwrap();
    refresh_flow(dir.path(), &emit, probe.rebuild(&[]), false).unwrap();
    assert_eq!(disk_paths(dir.path()), before);
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), theirs, "nothing is written through the junction");
    let data = yaml(dir.path());
    assert!(get_node(&data, &rel(&["100.WORK", "03.Link"])).is_none(), "a junction is not indexed");
    assert!(get_node(&data, &rel(&["100.WORK", "01.A"])).is_some());
}

#[test]
fn details_and_type_edits_reach_the_search_index() {
    let dir = work("cmd-search");
    let p = rel(&["100.WORK", "01.A"]);
    let search = |q: &str| Store::open_or_create(dir.path()).unwrap().search(&parse_query(q)).unwrap();
    with_search_index(dir.path(), mutations::set_node_type(dir.path(), &p, EditableType::Wkb, None)).unwrap();
    assert_eq!(search("type:worknode"), std::slice::from_ref(&p));
    let m = with_search_index(dir.path(), mutations::set_details(dir.path(), &p, None, Some("Zed"))).unwrap();
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
    assert_eq!(search("client:Zed"), [p]);
}

// Startup state: a synced, saved tree and a full index, so the next mutation updates the index in place.
fn indexed(tag: &str) -> TempDir {
    let dir = academic(tag);
    dir.mkdir("100.ACADEMIC/01.Math/.ant");
    std::fs::write(dir.path().join("100.ACADEMIC/01.Math/.ant/info.json"), r#"{"owner": "Mike"}"#).unwrap();
    let data = synced_yaml(dir.path());
    search_index::rebuild(dir.path(), &data).unwrap();
    dir
}

type IndexState = (Vec<(String, String, String)>, Vec<Vec<Vec<String>>>);

fn index_state(dir: &TempDir) -> IndexState {
    let store = Store::open_or_create(dir.path()).unwrap();
    let queries = ["", "type:NODE", "status:done", "client:Mike", "in:100.ACADEMIC new", "physics"];
    (store.field_rows().unwrap(), queries.iter().map(|q| store.search(&parse_query(q)).unwrap()).collect())
}

fn assert_matches_full_rebuild(dir: &TempDir, m: &Mutation) {
    assert!(m.warnings.is_empty() && m.tree.is_none(), "{:?}", m.warnings);
    let incremental = index_state(dir);
    search_index::rebuild(dir.path(), &yaml(dir.path())).unwrap();
    assert_eq!(incremental, index_state(dir));
}

#[test]
fn adds_update_the_search_index_like_a_full_rebuild() {
    let dir = indexed("cmd-inc-add");
    let probe = Probe::new();
    let emit = probe.emit();
    for parent in [&["100.ACADEMIC"][..], &["100.ACADEMIC", "01.Math"]] {
        let added = mutations::add_node(dir.path(), &rel(parent), NewKind::Node);
        let m = with_index(dir.path(), added, &emit, no_quick, probe.rebuild(&[])).unwrap();
        assert_eq!(m.touched, [m.select.clone().unwrap()]);
        assert_matches_full_rebuild(&dir, &m);
    }
}

#[test]
fn deletes_update_the_search_index_like_a_full_rebuild() {
    let dir = indexed("cmd-inc-delete");
    let storage = Storage::resolve(dir.path().to_path_buf());
    let probe = Probe::new();
    let m = delete(&storage, &probe, &["100.ACADEMIC", "01.Math"], false, ok_recycle).unwrap();
    assert_matches_full_rebuild(&dir, &m);
    let ghost = delete(&storage, &probe, &["100.ACADEMIC", "03.Ghost"], true, |_| panic!("no disk delete")).unwrap();
    assert_matches_full_rebuild(&dir, &ghost);
}

#[test]
fn renames_and_moves_update_the_search_index_like_a_full_rebuild() {
    let dir = indexed("cmd-inc-move");
    let probe = Probe::new();
    let emit = probe.emit();
    let renamed = mutations::rename_node(dir.path(), &rel(&["100.ACADEMIC", "01.Math"]), "Physics");
    let m = with_index(dir.path(), renamed, &emit, no_quick, probe.rebuild(&[])).unwrap();
    assert_matches_full_rebuild(&dir, &m);
    let moved = mutations::move_node(dir.path(), &rel(&["100.ACADEMIC", "01.Physics"]), MoveDirection::Down);
    let m = with_index(dir.path(), moved, &emit, no_quick, probe.rebuild(&[])).unwrap();
    assert_eq!(m.select, Some(rel(&["100.ACADEMIC", "02.Physics"])));
    assert_matches_full_rebuild(&dir, &m);
}

#[test]
fn a_folder_added_deep_in_a_touched_subtree_falls_back_to_the_full_snapshot() {
    let dir = indexed("cmd-inc-deep");
    dir.mkdir("100.ACADEMIC/01.Math/05.Deep");
    let probe = Probe::new();
    let emit = probe.emit();
    let renamed = mutations::rename_node(dir.path(), &rel(&["100.ACADEMIC"]), "School");
    let m = with_index(dir.path(), renamed, &emit, no_quick, probe.rebuild(&[])).unwrap();
    assert!(m.tree.as_ref().is_some_and(|t| t.yaml_changed && !t.nodes.is_empty()) && m.levels.is_empty());
    let incremental = index_state(&dir);
    search_index::rebuild(dir.path(), &yaml(dir.path())).unwrap();
    assert_eq!(incremental, index_state(&dir));
    let search = Store::open_or_create(dir.path()).unwrap().search(&parse_query("deep")).unwrap();
    assert_eq!(search, [rel(&["100.SCHOOL", "01.Math", "05.Deep"])]);
}

#[test]
fn field_edits_update_the_search_index_like_a_full_rebuild() {
    let dir = indexed("cmd-inc-fields");
    let (bio, math) = (rel(&["100.ACADEMIC", "02.Bio"]), rel(&["100.ACADEMIC", "01.Math"]));
    let m = with_search_index(dir.path(), mutations::set_node_type(dir.path(), &bio, EditableType::Wkb, Some(WkbStatus::Hold))).unwrap();
    assert_matches_full_rebuild(&dir, &m);
    let m = with_search_index(dir.path(), mutations::set_details(dir.path(), &bio, Some(WkbStatus::Done), Some("Zed"))).unwrap();
    assert_matches_full_rebuild(&dir, &m);
    let m = with_search_index(dir.path(), mutations::set_favorite(dir.path(), &math, true)).unwrap();
    assert_matches_full_rebuild(&dir, &m);
    let m = with_search_index(dir.path(), mutations::set_important(dir.path(), &bio, true)).unwrap();
    assert_matches_full_rebuild(&dir, &m);
    let m = with_search_index(dir.path(), mutations::set_user_flag(dir.path(), &rel(&["100.ACADEMIC", "01.Math", "01.Algebra"]), crate::domain::config::DATA_FLAG, true)).unwrap();
    assert_matches_full_rebuild(&dir, &m);
}

#[test]
fn dropped_files_keep_the_search_index_like_a_full_rebuild() {
    let dir = indexed("cmd-inc-drop");
    let outside = TempDir::new("cmd-inc-drop-src");
    let file = outside.path().join("scan.pdf");
    std::fs::write(&file, "x").unwrap();
    let m = with_search_index(dir.path(), mutations::drop_files(dir.path(), &rel(&["100.ACADEMIC", "01.Math"]), &[file], false, &[], &|_: &std::path::Path| Ok(())).map(|o| o.mutation)).unwrap();
    assert!(dir.path().join("100.ACADEMIC/01.Math/98.Math/scan.pdf").is_file());
    assert_eq!(m.touched, [rel(&["100.ACADEMIC", "01.Math", "98.Math"]), rel(&["100.ACADEMIC", "01.Math"])]);
    assert_matches_full_rebuild(&dir, &m);
    let search = Store::open_or_create(dir.path()).unwrap().search(&parse_query("in:/100.ACADEMIC/01.Math/98.Math")).unwrap();
    assert_eq!(search, [rel(&["100.ACADEMIC", "01.Math", "98.Math"])]);
}

#[test]
fn the_transfer_dialog_names_the_review_folder_files_land_in_but_the_node_for_folders() {
    let dir = indexed("cmd-landing-name");
    let outside = TempDir::new("cmd-landing-name-src");
    let file = outside.path().join("scan.pdf");
    std::fs::write(&file, "x").unwrap();
    let math = rel(&["100.ACADEMIC", "01.Math"]);
    assert_eq!(file_drop::landing_name(dir.path(), &math, std::slice::from_ref(&file)), "98.Math");
    assert_eq!(file_drop::landing_name(dir.path(), &math, &[file, outside.path().to_path_buf()]), "01.Math");
    assert_eq!(file_drop::landing_name(dir.path(), &rel(&["100.ACADEMIC", "09.Missing"]), &[]), "09.Missing");
}

#[test]
fn a_failed_quick_update_falls_back_to_a_full_rebuild_and_says_so() {
    let dir = indexed("cmd-inc-fallback");
    // Only the quick update deletes the digest row; the full rebuild replaces it, which fires no delete trigger.
    let conn = rusqlite::Connection::open(crate::infra::storage::db::db_path(dir.path())).unwrap();
    conn.execute_batch("CREATE TRIGGER fail_quick BEFORE DELETE ON meta BEGIN SELECT RAISE(ABORT, 'boom'); END;").unwrap();
    drop(conn);
    let m = with_search_index(dir.path(), mutations::add_node(dir.path(), &rel(&["100.ACADEMIC"]), NewKind::Node)).unwrap();
    assert_eq!(m.warnings.len(), 1, "{:?}", m.warnings);
    assert!(m.warnings[0].contains("rebuilt in full") && m.warnings[0].contains("boom"), "{:?}", m.warnings);
    let search = Store::open_or_create(dir.path()).unwrap().search(&parse_query("in:/100.ACADEMIC/04.New-Node")).unwrap();
    assert_eq!(search, [rel(&["100.ACADEMIC", "04.New-Node"]), rel(&["100.ACADEMIC", "04.New-Node", "REC.New-Node"]), rel(&["100.ACADEMIC", "04.New-Node", "REV.New-Node"]), rel(&["100.ACADEMIC", "04.New-Node", "SS.New-Node"])]);
}

#[test]
fn a_manual_update_check_ignores_the_skipped_version() {
    let dir = work("cmd-skip");
    dir.mkdir(".ant");
    std::fs::write(skip_path(dir.path()), " 9.9.9 \n").unwrap();
    assert_eq!(skipped_for(dir.path(), false).unwrap(), "9.9.9");
    assert_eq!(skipped_for(dir.path(), true).unwrap(), "");
}

#[test]
fn command_arguments_deserialize_from_the_frontend_values() {
    assert_eq!(serde_yaml::from_str::<MoveDirection>("up").unwrap(), MoveDirection::Up);
    assert_eq!(serde_yaml::from_str::<EditableType>("WKB").unwrap(), EditableType::Wkb);
    assert_eq!(serde_yaml::from_str::<WkbStatus>("for-review").unwrap(), WkbStatus::ForReview);
}
