// Drops checked on a throwaway storage, with the files coming from a folder outside it.
use std::fs;

use serde_yaml::Value;

use super::transfer::{copy_whole, move_across, remove_original};
use super::*;
use crate::services::mutations::source_path;
use crate::test_support::{names, ok_recycle, rel, storage, synced_yaml, yaml, TempDir};

const TREE: &str = "100.PERSONAL:
  type: NODE-L1
  98.PERSONAL: {type: REV-L2}
  03.Toki:
    type: NODE-L2
    98.Toki: {type: REV-L2}
  04.Data:
    type: NODE-L2
    flags: data
  05.Bare:
    type: NODE-L2
  06.Ghost:
    type: NODE-L2
  PJ.001_Board:
    type: WKB-L2
";
const DIRS: &[&str] = &[
    "100.PERSONAL/98.PERSONAL",
    "100.PERSONAL/03.Toki/98.Toki",
    "100.PERSONAL/04.Data",
    "100.PERSONAL/05.Bare",
    "100.PERSONAL/PJ.001_Board",
];

fn fixture(tag: &str) -> (TempDir, TempDir) {
    let outside = TempDir::new(&format!("{tag}-src"));
    fs::write(outside.path().join("report.pdf"), "new").unwrap();
    fs::write(outside.path().join("notes"), "n").unwrap();
    (storage(tag, DIRS, TREE), outside)
}

fn drop_at(dir: &TempDir, src: &TempDir, target: &[&str], files: &[&str], copy: bool) -> R<DropOutcome> {
    let paths: Vec<PathBuf> = files.iter().map(|f| src.path().join(f)).collect();
    drop_files(dir.path(), &rel(target), &paths, copy, &[], &never_recycles)
}

fn placed(name: &str, folder: &[&str], copied: bool) -> PlacedFile {
    PlacedFile { name: name.to_string(), folder: rel(folder), copied }
}

fn never_recycles(_: &Path) -> Result<(), String> {
    Err("the tests have no Recycle Bin".to_string())
}

// A worknode folder outside the storage, carrying the id a .ant/dragpath.json would hold; the TempDir keeps it alive.
fn outside_worknode(tag: &str, name: &str, id: &str) -> (TempDir, PathBuf) {
    let root = TempDir::new(tag);
    let dir = root.path().join(name);
    fs::create_dir_all(dir.join(".ant")).unwrap();
    fs::write(dir.join(".ant/dragpath.json"), format!("{{\"id\": \"{id}\"}}\n")).unwrap();
    fs::write(dir.join("brief.txt"), "brief").unwrap();
    (root, dir)
}

#[test]
fn a_worknode_from_outside_moves_in_and_takes_the_next_track() {
    let (dir, _src) = fixture("drop-wkb");
    let (_outside, incoming) = outside_worknode("drop-wkb-in", "PJ.001_Incoming", "NEWID00000000001");
    let out = drop_files(dir.path(), &rel(&["100.PERSONAL"]), std::slice::from_ref(&incoming), false, &[], &never_recycles).unwrap();
    assert!(out.mutation.warnings.is_empty(), "{:?}", out.mutation.warnings);
    assert_eq!(out.placed, [placed("PJ.002_Incoming", &["100.PERSONAL"], false)]);
    assert_eq!(read(&dir, "100.PERSONAL/PJ.002_Incoming/brief.txt"), "brief");
    assert!(!incoming.exists());
    assert!(out.mutation.tree.is_some(), "a placed worknode is a yaml change, so the tree is read again");
}

#[test]
fn a_worknode_already_in_the_storage_is_reported_by_its_id_and_not_placed() {
    let (dir, _src) = fixture("drop-wkb-conflict");
    let mut data = yaml(dir.path());
    tree_store::get_node_mut(&mut data, &rel(&["100.PERSONAL", "PJ.001_Board"])).unwrap().insert("uid".into(), "EXISTINGID000001".into());
    tree_store::save(dir.path(), &data).unwrap();
    let (_outside, incoming) = outside_worknode("drop-wkb-dup", "PJ.009_Test", "EXISTINGID000001");
    let out = drop_files(dir.path(), &rel(&["100.PERSONAL"]), std::slice::from_ref(&incoming), false, &[], &never_recycles).unwrap();
    assert!(out.placed.is_empty());
    assert_eq!(out.conflicts.len(), 1, "{:?}", out.conflicts);
    assert_eq!(out.conflicts[0].existing, rel(&["100.PERSONAL", "PJ.001_Board"]));
    assert!(incoming.exists() && dir.path().join("100.PERSONAL/PJ.001_Board").is_dir());
}

#[test]
fn replacing_a_worknode_sends_the_existing_one_to_the_bin_and_places_the_new_one() {
    let (dir, _src) = fixture("drop-wkb-replace");
    let mut data = yaml(dir.path());
    tree_store::get_node_mut(&mut data, &rel(&["100.PERSONAL", "PJ.001_Board"])).unwrap().insert("uid".into(), "EXISTINGID000002".into());
    tree_store::save(dir.path(), &data).unwrap();
    let (_outside, incoming) = outside_worknode("drop-wkb-swap", "PJ.007_Other", "EXISTINGID000002");
    let sent = std::cell::RefCell::new(Vec::new());
    let bin = |p: &Path| {
        sent.borrow_mut().push(p.to_path_buf());
        fs::remove_dir_all(p).map_err(|e| e.to_string())
    };
    let out = drop_files(dir.path(), &rel(&["100.PERSONAL"]), std::slice::from_ref(&incoming), false, std::slice::from_ref(&incoming), &bin).unwrap();
    assert_eq!(sent.borrow().as_slice(), [dir.path().join("100.PERSONAL/PJ.001_Board")]);
    assert_eq!(out.placed, [placed("PJ.001_Other", &["100.PERSONAL"], false)]);
    assert!(out.conflicts.is_empty());
    assert_eq!(read(&dir, "100.PERSONAL/PJ.001_Other/brief.txt"), "brief");
}

fn with_uid(dir: &TempDir, parts: &[&str], id: &str) {
    let mut data = yaml(dir.path());
    tree_store::get_node_mut(&mut data, &rel(parts)).unwrap().insert("uid".into(), id.into());
    tree_store::save(dir.path(), &data).unwrap();
}

// Replaces the holder of `id` at `target` with a board from outside; the bin must stay unused unless a test passes its own.
fn replace_at(dir: &TempDir, target: &[&str], tag: &str, name: &str, id: &str, bin: &dyn Fn(&Path) -> Result<(), String>) -> (DropOutcome, TempDir, PathBuf) {
    let (outside, incoming) = outside_worknode(tag, name, id);
    let out = drop_files(dir.path(), &rel(target), std::slice::from_ref(&incoming), false, std::slice::from_ref(&incoming), bin).unwrap();
    (out, outside, incoming)
}

fn refused(out: &DropOutcome, incoming: &Path, why: &str) {
    assert!(out.placed.is_empty(), "{:?}", out.placed);
    assert!(out.mutation.warnings.iter().any(|w| w.contains(why)), "{:?}", out.mutation.warnings);
    assert!(incoming.join("brief.txt").is_file() && incoming.join(".ant/dragpath.json").is_file());
}

#[test]
fn a_replacement_whose_name_is_taken_leaves_the_old_worknode() {
    let (dir, _src) = fixture("drop-swap-taken");
    with_uid(&dir, &["100.PERSONAL", "PJ.001_Board"], "EXISTINGID000003");
    dir.mkdir("100.PERSONAL/PJ.001_Other");
    let (out, _outside, incoming) = replace_at(&dir, &["100.PERSONAL"], "drop-swap-taken-in", "PJ.007_Other", "EXISTINGID000003", &ok_recycle);
    refused(&out, &incoming, "already exists");
    assert!(dir.path().join("100.PERSONAL/PJ.001_Board").is_dir());
}

#[test]
fn only_a_worknode_can_be_replaced() {
    let owners: [&[&str]; 3] = [&["100.PERSONAL"], &["100.PERSONAL", "03.Toki"], &["100.PERSONAL", "98.PERSONAL"]];
    for (n, owner) in owners.into_iter().enumerate() {
        let (dir, _src) = fixture(&format!("drop-swap-node-{n}"));
        with_uid(&dir, owner, "EXISTINGID000004");
        let sent = std::cell::Cell::new(false);
        let bin = |_: &Path| {
            sent.set(true);
            Ok(())
        };
        let (out, _outside, incoming) = replace_at(&dir, &["100.PERSONAL", "04.Data"], &format!("drop-swap-node-in-{n}"), "PJ.007_Other", "EXISTINGID000004", &bin);
        refused(&out, &incoming, "only a worknode");
        assert!(!sent.get(), "{owner:?}");
    }
}

#[test]
fn a_worknode_cannot_be_replaced_from_inside_itself() {
    let (dir, _src) = fixture("drop-swap-inside");
    with_uid(&dir, &["100.PERSONAL", "PJ.001_Board"], "EXISTINGID000005");
    let (out, _outside, incoming) = replace_at(&dir, &["100.PERSONAL", "PJ.001_Board"], "drop-swap-inside-in", "PJ.007_Other", "EXISTINGID000005", &ok_recycle);
    refused(&out, &incoming, "inside");
    assert!(dir.path().join("100.PERSONAL/PJ.001_Board").is_dir());
}

#[test]
fn a_refused_recycle_puts_the_new_worknode_back_and_keeps_the_old_one() {
    let (dir, _src) = fixture("drop-swap-bin");
    with_uid(&dir, &["100.PERSONAL", "PJ.001_Board"], "EXISTINGID000006");
    let before = names(&dir.path().join("100.PERSONAL"));
    let (out, _outside, incoming) = replace_at(&dir, &["100.PERSONAL"], "drop-swap-bin-in", "PJ.007_Other", "EXISTINGID000006", &never_recycles);
    refused(&out, &incoming, "no Recycle Bin");
    assert_eq!(names(&dir.path().join("100.PERSONAL")), before);
}

#[test]
fn a_final_name_lost_after_the_recycle_puts_the_new_worknode_back() {
    let (dir, _src) = fixture("drop-swap-lost");
    with_uid(&dir, &["100.PERSONAL", "PJ.001_Board"], "EXISTINGID000007");
    let taken = dir.path().join("100.PERSONAL/PJ.001_Other");
    let bin = |p: &Path| {
        fs::remove_dir_all(p).map_err(|e| e.to_string())?;
        fs::create_dir(&taken).map_err(|e| e.to_string())
    };
    let (out, _outside, incoming) = replace_at(&dir, &["100.PERSONAL"], "drop-swap-lost-in", "PJ.007_Other", "EXISTINGID000007", &bin);
    refused(&out, &incoming, "Recycle Bin");
    assert!(names(&dir.path().join("100.PERSONAL")).iter().all(|n| !n.contains("PJ.001_Other.")), "the temporary name stayed");
}

#[test]
fn a_replacement_may_take_the_name_of_the_worknode_it_replaces() {
    let (dir, _src) = fixture("drop-swap-same");
    with_uid(&dir, &["100.PERSONAL", "PJ.001_Board"], "EXISTINGID000008");
    let (out, _outside, incoming) = replace_at(&dir, &["100.PERSONAL"], "drop-swap-same-in", "PJ.009_Board", "EXISTINGID000008", &ok_recycle);
    assert_eq!(out.placed, [placed("PJ.001_Board", &["100.PERSONAL"], false)]);
    assert!(!incoming.exists());
    assert_eq!(read(&dir, "100.PERSONAL/PJ.001_Board/brief.txt"), "brief");
    assert!(names(&dir.path().join("100.PERSONAL")).iter().all(|n| !n.contains("replacing")));
}

#[cfg(windows)]
#[test]
fn the_destination_stays_held_while_the_replaced_worknode_goes_to_the_bin() {
    let (dir, _src) = fixture("drop-swap-held");
    with_uid(&dir, &["100.PERSONAL", "PJ.001_Board"], "EXISTINGID000010");
    let p = |n: &str| dir.path().join(n);
    let bin = |path: &Path| {
        assert!(fs::rename(p("100.PERSONAL"), p("100.Swapped")).is_err());
        fs::remove_dir_all(path).map_err(|e| e.to_string())
    };
    let (out, _outside, _incoming) = replace_at(&dir, &["100.PERSONAL"], "drop-swap-held-in", "PJ.007_Other", "EXISTINGID000010", &bin);
    assert_eq!(out.placed, [placed("PJ.001_Other", &["100.PERSONAL"], false)]);
    fs::rename(p("100.PERSONAL"), p("100.Swapped")).unwrap();
}

#[cfg(windows)]
#[test]
fn a_destination_behind_a_junction_takes_no_file() {
    let (dir, src) = fixture("drop-junction");
    let outside = TempDir::new("drop-junction-outside");
    let link = dir.path().join("100.PERSONAL").join("04.Data");
    fs::remove_dir(&link).unwrap();
    if !crate::test_support::junction(&link, outside.path()) {
        eprintln!("skipped: could not create a junction");
        return;
    }
    let out = drop_at(&dir, &src, &["100.PERSONAL", "04.Data"], &["report.pdf"], false);
    assert!(out.map_or(true, |o| o.placed.is_empty()));
    assert!(src.path().join("report.pdf").is_file() && names(outside.path()).is_empty());
    fs::remove_dir(&link).unwrap();
}

#[test]
fn a_worknode_copy_keeps_the_original_and_takes_a_track_and_an_id_of_its_own() {
    let (dir, _src) = fixture("drop-wkb-copy");
    let (_outside, incoming) = outside_worknode("drop-wkb-copy-in", "PJ.001_Board", "COPYID0000000001");
    let out = drop_files(dir.path(), &rel(&["100.PERSONAL"]), std::slice::from_ref(&incoming), true, &[], &never_recycles).unwrap();
    assert!(out.mutation.warnings.is_empty(), "{:?}", out.mutation.warnings);
    assert_eq!(out.placed, [placed("PJ.002_Board", &["100.PERSONAL"], false)]);
    assert!(incoming.join("brief.txt").is_file() && dir.path().join("100.PERSONAL/PJ.002_Board/brief.txt").is_file());
    let uid = tree_store::get_node(&yaml(dir.path()), &rel(&["100.PERSONAL", "PJ.002_Board"])).and_then(|n| n.get("uid")).and_then(Value::as_str).map(str::to_string);
    assert!(uid.as_deref().is_some_and(|id| id != "COPYID0000000001"), "{uid:?}");
}

#[test]
fn a_folder_moved_across_drives_is_copied_whole_and_then_removed() {
    let outside = TempDir::new("across-src");
    let from = outside.path().join("PJ.050_X");
    fs::create_dir_all(from.join("sub")).unwrap();
    fs::write(from.join("sub/a.txt"), "a").unwrap();
    let other = TempDir::new("across-dst");
    let to = other.path().join("PJ.050_X");
    assert_eq!(move_across(&from, &to, &ok_recycle).unwrap(), None);
    assert_eq!(fs::read_to_string(to.join("sub/a.txt")).unwrap(), "a");
    assert!(!from.exists());
}

// A folder and its copy on two throwaway drives, as `move_across` leaves them just before removing the original.
fn copied_folder(tag: &str) -> (TempDir, TempDir, PathBuf, PathBuf) {
    let outside = TempDir::new(&format!("{tag}-src"));
    let from = outside.path().join("Folder");
    fs::create_dir_all(from.join("sub")).unwrap();
    fs::write(from.join("sub/a.txt"), "a").unwrap();
    let other = TempDir::new(&format!("{tag}-dst"));
    let to = other.path().join("Folder");
    copy_whole(&from, &to).unwrap();
    (outside, other, from, to)
}

fn keeps_the_original(from: &Path, to: &Path) {
    let note = remove_original(from, to, &ok_recycle).expect("the note says the original stayed");
    assert!(note.contains("the original could not be removed"), "{note}");
    assert!(from.exists());
}

#[test]
fn an_original_that_gained_or_changed_files_after_the_copy_stays() {
    let (_a, _b, from, to) = copied_folder("across-added");
    fs::write(from.join("sub/late.txt"), "late").unwrap();
    keeps_the_original(&from, &to);
    assert_eq!(fs::read_to_string(from.join("sub/late.txt")).unwrap(), "late");

    let (_a, _b, from, to) = copied_folder("across-grown");
    fs::write(from.join("sub/a.txt"), "longer").unwrap();
    keeps_the_original(&from, &to);

    let (_a, _b, from, to) = copied_folder("across-touched");
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
    fs::File::options().write(true).open(from.join("sub/a.txt")).unwrap().set_modified(later).unwrap();
    keeps_the_original(&from, &to);

    let (_a, _b, from, to) = copied_folder("across-file");
    fs::write(from.join("sub/a.txt"), "longer").unwrap();
    keeps_the_original(&from.join("sub/a.txt"), &to.join("sub/a.txt"));
}

#[test]
fn an_unchanged_original_goes_to_the_bin_and_a_refusal_keeps_it() {
    let (_a, _b, from, to) = copied_folder("across-bin");
    let sent = std::cell::RefCell::new(Vec::new());
    let bin = |p: &Path| {
        sent.borrow_mut().push(p.to_path_buf());
        Ok(())
    };
    assert_eq!(remove_original(&from, &to, &bin), None);
    assert_eq!(sent.borrow().as_slice(), std::slice::from_ref(&from));
    let note = remove_original(&from, &to, &never_recycles).expect("a refusal is reported");
    assert!(note.contains("no Recycle Bin"), "{note}");
    assert!(from.join("sub/a.txt").is_file());
}

#[test]
fn a_copy_onto_an_existing_folder_fails_and_leaves_its_contents() {
    let outside = TempDir::new("whole-src");
    let from = outside.path().join("Folder");
    fs::create_dir(&from).unwrap();
    fs::write(from.join("new.txt"), "new").unwrap();
    let other = TempDir::new("whole-dst");
    let to = other.path().join("Folder");
    fs::create_dir(&to).unwrap();
    fs::write(to.join("keep.txt"), "keep").unwrap();
    assert!(copy_whole(&from, &to).is_err());
    assert_eq!(names(&to), ["keep.txt"]);
    assert_eq!(fs::read_to_string(to.join("keep.txt")).unwrap(), "keep");
}

fn read(dir: &TempDir, rel: &str) -> String {
    fs::read_to_string(dir.path().join(rel)).unwrap()
}

#[test]
fn a_move_lands_in_the_destination_and_removes_the_source() {
    let (dir, src) = fixture("drop-move");
    let out = drop_at(&dir, &src, &["100.PERSONAL", "04.Data"], &["report.pdf", "notes"], false).unwrap();
    assert!(out.mutation.warnings.is_empty(), "{:?}", out.mutation.warnings);
    assert_eq!(out.placed, [placed("report.pdf", &["100.PERSONAL", "04.Data"], false), placed("notes", &["100.PERSONAL", "04.Data"], false)]);
    assert_eq!(read(&dir, "100.PERSONAL/04.Data/report.pdf"), "new");
    assert!(dir.path().join("100.PERSONAL/04.Data/notes").is_file());
    assert!(names(src.path()).is_empty());
}

#[test]
fn a_copy_lands_with_a_numbered_name_and_keeps_the_source() {
    let (dir, src) = fixture("drop-copy");
    fs::write(dir.path().join("100.PERSONAL/03.Toki/98.Toki/report.pdf"), "old").unwrap();
    let out = drop_at(&dir, &src, &["100.PERSONAL", "03.Toki"], &["report.pdf"], true).unwrap();
    assert!(out.mutation.warnings.is_empty(), "{:?}", out.mutation.warnings);
    assert_eq!(out.placed, [placed("report (2).pdf", &["100.PERSONAL", "03.Toki", "98.Toki"], true)]);
    assert_eq!(read(&dir, "100.PERSONAL/03.Toki/98.Toki/report.pdf"), "old");
    assert_eq!(read(&dir, "100.PERSONAL/03.Toki/98.Toki/report (2).pdf"), "new");
    assert!(src.path().join("report.pdf").is_file());
    let out = drop_at(&dir, &src, &["100.PERSONAL", "03.Toki"], &["report.pdf"], false).unwrap();
    assert_eq!(out.placed, [placed("report (3).pdf", &["100.PERSONAL", "03.Toki", "98.Toki"], false)]);
    assert!(dir.path().join("100.PERSONAL/03.Toki/98.Toki/report (3).pdf").is_file());
    assert!(!src.path().join("report.pdf").exists());
}

#[test]
fn main_nodes_and_worknodes_follow_the_drop_rules() {
    let (dir, src) = fixture("drop-rules");
    drop_at(&dir, &src, &["100.PERSONAL"], &["report.pdf"], true).unwrap();
    assert!(dir.path().join("100.PERSONAL/98.PERSONAL/report.pdf").is_file());
    drop_at(&dir, &src, &["100.PERSONAL", "PJ.001_Board"], &["report.pdf"], true).unwrap();
    assert!(dir.path().join("100.PERSONAL/PJ.001_Board/report.pdf").is_file());
    drop_at(&dir, &src, &["100.PERSONAL", "03.Toki", "98.Toki"], &["notes"], true).unwrap();
    assert!(dir.path().join("100.PERSONAL/03.Toki/98.Toki/notes").is_file());
}

#[test]
fn a_refused_target_changes_nothing_on_disk() {
    let (dir, src) = fixture("drop-refused");
    let before = names(&dir.path().join("100.PERSONAL"));
    let refused = [
        &["100.PERSONAL", "06.Ghost"][..],
        &["999.Settings"],
        &[],
    ];
    for target in refused {
        assert!(drop_at(&dir, &src, target, &["report.pdf"], false).is_err(), "{target:?}");
    }
    assert_eq!(names(&dir.path().join("100.PERSONAL")), before);
    assert_eq!(names(src.path()), ["notes", "report.pdf"]);
}

#[test]
fn a_drop_on_a_node_without_a_review_folder_makes_one_and_lands_there() {
    let (dir, src) = fixture("drop-makes-review");
    drop_at(&dir, &src, &["100.PERSONAL", "05.Bare"], &["report.pdf"], true).unwrap();
    let reviews: Vec<String> = names(&dir.path().join("100.PERSONAL/05.Bare"));
    assert_eq!(reviews.len(), 1, "{reviews:?}");
    assert!(dir.path().join("100.PERSONAL/05.Bare").join(&reviews[0]).join("report.pdf").is_file(), "{reviews:?}");
}

#[test]
fn a_plain_folder_lands_whole_while_missing_and_app_files_are_reported() {
    let (dir, src) = fixture("drop-skip");
    src.mkdir("Folder");
    let lock_like = dir.path().join("999.Settings/00.Core/keep.txt");
    fs::write(&lock_like, "app").unwrap();
    let paths = [src.path().join("Folder"), src.path().join("gone.txt"), lock_like.clone(), src.path().join("notes")];
    let out = drop_files(dir.path(), &rel(&["100.PERSONAL", "04.Data"]), &paths, false, &[], &never_recycles).unwrap();
    let m = &out.mutation;
    assert_eq!(out.placed, [placed("Folder", &["100.PERSONAL", "04.Data"], false), placed("notes", &["100.PERSONAL", "04.Data"], false)]);
    assert_eq!(m.warnings.len(), 2, "{:?}", m.warnings);
    assert!(m.warnings[1].contains("belongs to Folder Manager"), "{:?}", m.warnings);
    assert!(!src.path().join("Folder").exists() && lock_like.is_file());
    assert_eq!(names(&dir.path().join("100.PERSONAL/04.Data")), ["Folder", "notes"]);
}

#[test]
fn app_folders_and_tracked_nodes_dropped_from_explorer_stay_where_they_are() {
    let (dir, _src) = fixture("drop-own");
    dir.mkdir("backup/old");
    fs::write(dir.path().join(".ant/keep.txt"), "keep").unwrap();
    dir.mkdir("100.PERSONAL/PJ.001_Board/Loose");
    let sources = [".ant", "backup", "999.Settings", "100.PERSONAL/03.Toki", "100.PERSONAL/PJ.001_Board/Loose"];
    for source in sources {
        let path = dir.path().join(source);
        let out = drop_files(dir.path(), &rel(&["100.PERSONAL", "04.Data"]), std::slice::from_ref(&path), false, &[], &never_recycles);
        let out = out.unwrap_or_else(|e| panic!("{source}: {e:?}"));
        assert!(out.placed.is_empty(), "{source}: {:?}", out.placed);
        assert!(path.is_dir(), "{source}");
    }
    assert_eq!(read(&dir, ".ant/keep.txt"), "keep");
    assert!(names(&dir.path().join("100.PERSONAL/04.Data")).is_empty());
}

#[test]
fn a_tracked_node_copied_inside_the_storage_keeps_its_source_while_a_move_stays_refused() {
    let (dir, _src) = fixture("drop-own-copy");
    let node = rel(&["100.PERSONAL", "03.Toki"]);
    let target = rel(&["100.PERSONAL", "04.Data"]);
    let source = dir.path().join("100.PERSONAL/03.Toki");
    fs::write(source.join("plan.txt"), "plan").unwrap();
    let moved = drop_files(dir.path(), &target, std::slice::from_ref(&source), false, &[], &never_recycles).unwrap();
    assert!(moved.placed.is_empty() && moved.mutation.warnings[0].contains(ALREADY_INSIDE), "{:?}", moved.mutation.warnings);
    assert!(names(&dir.path().join("100.PERSONAL/04.Data")).is_empty());
    let copied = drop_files(dir.path(), &target, std::slice::from_ref(&source), true, &[], &never_recycles).unwrap();
    assert!(copied.mutation.warnings.is_empty(), "{:?}", copied.mutation.warnings);
    assert_eq!(copied.placed, [placed("03.Toki", &["100.PERSONAL", "04.Data"], true)]);
    assert_eq!(read(&dir, "100.PERSONAL/04.Data/03.Toki/plan.txt"), "plan");
    assert_eq!(read(&dir, "100.PERSONAL/03.Toki/plan.txt"), "plan");
    assert!(tree_store::get_node(&yaml(dir.path()), &node).is_some());
    assert!(tree_store::get_node(&synced_yaml(dir.path()), &node).is_some());
}

#[test]
fn app_folders_are_refused_for_a_copy_too() {
    let (dir, _src) = fixture("drop-own-copy-app");
    dir.mkdir("backup");
    for source in [".ant", "backup", "999.Settings"] {
        let out = drop_files(dir.path(), &rel(&["100.PERSONAL", "04.Data"]), &[dir.path().join(source)], true, &[], &never_recycles).unwrap();
        assert!(out.placed.is_empty(), "{source}: {:?}", out.placed);
    }
    assert!(names(&dir.path().join("100.PERSONAL/04.Data")).is_empty());
}

#[test]
fn an_untracked_folder_moved_inside_the_app_still_moves_but_app_folders_do_not() {
    let (dir, _src) = fixture("drop-inner");
    dir.mkdir("100.PERSONAL/04.Data/Loose/sub");
    let target = rel(&["100.PERSONAL", "PJ.001_Board"]);
    let loose = source_path(dir.path(), &rel(&["100.PERSONAL", "04.Data", "Loose"])).unwrap();
    let out = move_in(dir.path(), &target, std::slice::from_ref(&loose), false, &never_recycles).unwrap();
    assert!(out.mutation.warnings.is_empty(), "{:?}", out.mutation.warnings);
    assert_eq!(out.placed, [placed("Loose", &["100.PERSONAL", "PJ.001_Board"], false)]);
    assert!(!loose.exists() && dir.path().join("100.PERSONAL/PJ.001_Board/Loose/sub").is_dir());
    dir.mkdir("backup");
    let backup = source_path(dir.path(), &rel(&["backup"])).unwrap();
    let out = move_in(dir.path(), &target, std::slice::from_ref(&backup), false, &never_recycles).unwrap();
    assert!(out.placed.is_empty() && backup.is_dir(), "{:?}", out.placed);
    assert!(source_path(dir.path(), &rel(&[".ant"])).is_err());
    assert!(source_path(dir.path(), &rel(&["100.PERSONAL", "03.Toki"])).is_err());
}

#[test]
fn a_file_moved_onto_its_own_folder_stays_put() {
    let (dir, _src) = fixture("drop-same");
    let own = dir.path().join("100.PERSONAL/04.Data/a.txt");
    fs::write(&own, "a").unwrap();
    let out = drop_files(dir.path(), &rel(&["100.PERSONAL", "04.Data"]), std::slice::from_ref(&own), false, &[], &never_recycles).unwrap();
    assert!(out.placed.is_empty());
    let m = &out.mutation;
    assert!(m.warnings[0].contains("already in this folder"), "{:?}", m.warnings);
    assert_eq!(names(&dir.path().join("100.PERSONAL/04.Data")), ["a.txt"]);
}

#[test]
fn a_drop_on_a_review_link_lands_in_the_folder_it_opens() {
    let (dir, src) = fixture("drop-link");
    dir.mkdir("998.Review");
    fs::write(dir.path().join("998.Review/103.00.Toki.lnk"), "").unwrap();
    let out = drop_at(&dir, &src, &["998.Review", "103.00.Toki"], &["notes"], false).unwrap();
    assert_eq!(out.placed, [placed("notes", &["100.PERSONAL", "03.Toki", "98.Toki"], false)]);
    assert!(dir.path().join("100.PERSONAL/03.Toki/98.Toki/notes").is_file());
    assert!(drop_at(&dir, &src, &["998.Review", "999.Gone"], &["report.pdf"], false).is_err());
}

#[test]
fn the_tree_gets_the_destination_level_back() {
    let (dir, src) = fixture("drop-tree");
    let mut data = crate::test_support::yaml(dir.path());
    tree_store::sync(dir.path(), &mut data).unwrap();
    tree_store::save(dir.path(), &data).unwrap();
    let m = drop_at(&dir, &src, &["100.PERSONAL", "03.Toki"], &["notes"], false).unwrap().mutation;
    assert!(m.tree.is_none());
    let review = rel(&["100.PERSONAL", "03.Toki", "98.Toki"]);
    assert_eq!(m.touched, [review.clone(), rel(&["100.PERSONAL", "03.Toki"])]);
    assert_eq!(m.levels[0].parent, rel(&["100.PERSONAL", "03.Toki"]));
    assert!(m.levels[0].children.iter().any(|n| n.rel_parts == review));
}

#[test]
fn a_file_already_in_the_storage_moves_to_another_folder_and_a_copy_keeps_the_original() {
    let (dir, _src) = fixture("drop-internal");
    let original = dir.path().join("100.PERSONAL/03.Toki/98.Toki/inside.txt");
    fs::write(&original, "i").unwrap();
    let out = drop_files(dir.path(), &rel(&["100.PERSONAL", "04.Data"]), std::slice::from_ref(&original), false, &[], &never_recycles).unwrap();
    assert!(!original.exists());
    let landed = dir.path().join(out.placed[0].folder.join("/")).join("inside.txt");
    assert_eq!(fs::read_to_string(&landed).unwrap(), "i");
    assert!(out.mutation.touched.contains(&rel(&["100.PERSONAL", "03.Toki", "98.Toki"])), "{:?}", out.mutation.touched);
    fs::write(&original, "again").unwrap();
    drop_files(dir.path(), &rel(&["100.PERSONAL", "04.Data"]), std::slice::from_ref(&original), true, &[], &never_recycles).unwrap();
    assert!(original.exists());
}
