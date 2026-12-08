use std::collections::HashSet;
use std::fs;

use proptest::prelude::*;

use super::{apply, downloads, plan, Picks, PlannedFile};
use crate::infra::fs_safe::validate_component;
use crate::test_support::{rel, TempDir};

const FOLDER: &str = "REV.Test";
const DICT: &str = "# D\n## Fans\n- term: sensei\n- topics: noa ushio\n## Do not group\n- term: keep\n";

fn storage(files: &[&str], dict: Option<&str>) -> TempDir {
    let dir = TempDir::new("plan");
    dir.mkdir(FOLDER);
    for f in files {
        fs::write(dir.path().join(FOLDER).join(f), "x").unwrap();
    }
    if let Some(text) = dict {
        dir.mkdir(&format!("{FOLDER}/.ant"));
        fs::write(dir.path().join(FOLDER).join(".ant/dictionary.md"), text).unwrap();
    }
    dir
}

fn run(dir: &TempDir, only: &[&str], picks: Picks) -> Vec<PlannedFile> {
    let only: Vec<String> = only.iter().map(|s| s.to_string()).collect();
    plan(dir.path(), &rel(&[FOLDER]), &only, picks).unwrap()
}

fn names(rows: &[PlannedFile]) -> Vec<(&str, &str)> {
    rows.iter().map(|r| (r.file.as_str(), r.name.as_str())).collect()
}

fn reduce() -> Picks {
    Picks { reduce: true, ..Picks::default() }
}

fn group() -> Picks {
    Picks { group: true, ..Picks::default() }
}

#[test]
fn a_missing_or_empty_folder_plans_nothing() {
    let dir = storage(&[], None);
    assert!(run(&dir, &[], reduce()).is_empty());
    assert!(plan(dir.path(), &rel(&["REV.Gone"]), &[], reduce()).unwrap().is_empty());
}

#[test]
fn nothing_is_renamed_without_picks() {
    let dir = storage(&["image.png", "a_n.png"], None);
    assert!(run(&dir, &[], Picks::default()).iter().all(|r| r.name == r.file && r.folder.is_none() && r.project.is_none()));
}

#[test]
fn reduced_names_that_collide_get_a_counter() {
    let dir = storage(&["a.png", "a_n.png", "a_n .png"], None);
    assert_eq!(names(&run(&dir, &[], reduce())), [("a.png", "a.png"), ("a_n .png", "a (2).png"), ("a_n.png", "a (3).png")]);
}

#[test]
fn temporary_copies_are_never_touched() {
    let dir = storage(&["~$report.docx", "image.png"], None);
    let rows = run(&dir, &[], reduce());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].file, "image.png");
}

#[test]
fn removing_a_date_wins_over_adding_one() {
    let dir = storage(&["20240905_foto.jpg"], None);
    assert_eq!(run(&dir, &[], Picks { remove_date: true, add_date: true, ..Picks::default() })[0].name, "foto.jpg");
    let added = run(&dir, &[], Picks { add_date: true, ..Picks::default() });
    assert_eq!(added[0].name, "(24-09-05)_foto.jpg");
}

#[test]
fn symbols_go_last_and_stay_unique() {
    let dir = storage(&["[a].png", "a (1).png", "a.png"], None);
    assert_eq!(names(&run(&dir, &[], Picks { remove_symbols: true, ..Picks::default() })), [("[a].png", "a (2).png"), ("a (1).png", "a (1).png"), ("a.png", "a.png")]);
}

#[test]
fn only_narrows_the_rows_but_not_the_collision_check() {
    let dir = storage(&["a.png", "a_n.png"], None);
    assert_eq!(names(&run(&dir, &["a_n.png"], reduce())), [("a_n.png", "a (2).png")]);
}

#[test]
fn the_dictionary_moves_files_into_subfolders_without_landing_on_a_name() {
    let dir = storage(&["sensei-aaa.png", "sensei-bbb.png", "noa ushio-pic.png", "keep-pic.png", "other.txt"], Some(DICT));
    dir.mkdir(&format!("{FOLDER}/Fans"));
    fs::write(dir.path().join(FOLDER).join("Fans/aaa.png"), "x").unwrap();
    let rows = run(&dir, &[], group());
    let row = |file: &str| rows.iter().find(|r| r.file == file).unwrap();
    assert_eq!((row("sensei-aaa.png").folder.as_deref(), row("sensei-aaa.png").name.as_str()), (Some("Fans"), "aaa (2).png"));
    assert_eq!((row("sensei-bbb.png").folder.as_deref(), row("sensei-bbb.png").name.as_str()), (Some("Fans"), "bbb.png"));
    assert_eq!((row("noa ushio-pic.png").folder.as_deref(), row("noa ushio-pic.png").name.as_str()), (Some("Fans"), "Noa-Ushio-pic.png"));
    assert_eq!((row("keep-pic.png").folder.as_deref(), row("keep-pic.png").name.as_str()), (None, "pic.png"));
    assert_eq!(row("other.txt").folder, None);
}

#[test]
fn do_not_group_tidies_the_name_and_leaves_the_file() {
    let dir = storage(&["keep-pic.png", "pic.png"], Some("# D\n## Do not group\n- term: keep\n"));
    let rows = run(&dir, &[], group());
    assert!(rows.iter().all(|r| r.folder.is_none()));
    assert_eq!(names(&rows), [("keep-pic.png", "pic (2).png"), ("pic.png", "pic.png")]);
}

#[test]
fn grouped_files_are_left_out_of_the_project_sort() {
    let dir = storage(&["sensei-aaa.png"], Some(DICT));
    let rows = run(&dir, &[], Picks { group: true, sort: true, ..Picks::default() });
    assert!(rows[0].folder.is_some() && rows[0].project.is_none());
}

#[test]
fn removing_symbols_never_lands_on_a_file_already_in_the_subfolder() {
    let dir = storage(&["sensei-a (b).png"], Some(DICT));
    dir.mkdir(&format!("{FOLDER}/Fans"));
    fs::write(dir.path().join(FOLDER).join("Fans/a b.png"), "x").unwrap();
    let rows = run(&dir, &[], Picks { group: true, remove_symbols: true, ..Picks::default() });
    assert_ne!(rows[0].name, "a b.png");
}

#[test]
fn a_dictionary_heading_cannot_point_outside_the_folder() {
    let dir = storage(&["sensei-a.png"], Some("# D\n## ..\n- term: sensei\n"));
    let rows = run(&dir, &[], group());
    assert!(rows.iter().all(|r| r.folder.as_deref().is_none_or(|f| validate_component(f).is_ok())));
}

fn file_name() -> impl Strategy<Value = String> {
    ("[A-Za-z0-9][A-Za-z0-9 _()\\[\\]-]{0,8}[A-Za-z0-9]", "(\\.(png|txt|pdf))?", prop::sample::select(vec!["", "sensei-", "keep_", "noa ushio ", "20240905_", "image", "~"])).prop_map(|(stem, ext, lead)| format!("f{lead}{stem}{ext}"))
}

fn files() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(file_name(), 1..8).prop_map(|v| {
        let mut seen = HashSet::new();
        v.into_iter().filter(|f| seen.insert(f.to_lowercase())).collect()
    })
}

fn picks() -> impl Strategy<Value = Picks> {
    (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(|(reduce, sort, group, add_date, remove_date, remove_symbols)| Picks { reduce, sort, group, add_date, remove_date, remove_symbols })
}

fn assert_safe(rows: &[PlannedFile], existing: &HashSet<(Option<String>, String)>) -> Result<(), TestCaseError> {
    let mut seen = HashSet::new();
    for r in rows {
        prop_assert!(validate_component(&r.name).is_ok(), "{:?}", r);
        for part in r.folder.iter().flat_map(|f| f.split('/')) {
            prop_assert!(validate_component(part).is_ok(), "{:?}", r);
        }
        let key = (r.folder.clone(), r.name.to_lowercase());
        prop_assert!(seen.insert(key.clone()), "two files land on {key:?}");
        if r.folder.is_some() || r.name != r.file {
            prop_assert!(!existing.contains(&key) || (r.folder.is_none() && r.name == r.file), "{r:?} lands on an existing file");
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn a_plan_never_collides_and_stays_inside_the_folder(names in files(), mut picks in picks(), half in any::<bool>()) {
        picks.remove_symbols &= !picks.group;
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let dir = storage(&refs, Some(DICT));
        dir.mkdir(&format!("{FOLDER}/Fans"));
        fs::write(dir.path().join(FOLDER).join("Fans/aaa.png"), "x").unwrap();
        let only: Vec<&str> = if half { refs.iter().step_by(2).copied().collect() } else { Vec::new() };
        let rows = run(&dir, &only, picks);
        let mut existing: HashSet<(Option<String>, String)> = names.iter().filter(|n| !n.starts_with("f~") && !only.is_empty() && !only.contains(&n.as_str())).map(|n| (None, n.to_lowercase())).collect();
        existing.insert((Some("Fans".to_string()), "aaa.png".to_string()));
        assert_safe(&rows, &existing)?;
        for r in &rows {
            prop_assert!(!r.file.starts_with('~') && names.contains(&r.file));
        }
    }

    #[test]
    fn the_same_folder_plans_the_same_rows(names in files(), picks in picks()) {
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let dir = storage(&refs, Some(DICT));
        let picks = Picks { add_date: false, ..picks };
        let (a, b) = (run(&dir, &[], picks), run(&dir, &[], picks));
        prop_assert_eq!(names_of(&a), names_of(&b));
    }
}

fn names_of(rows: &[PlannedFile]) -> Vec<(String, String, Option<String>)> {
    rows.iter().map(|r| (r.file.clone(), r.name.clone(), r.folder.clone())).collect()
}

#[test]
fn an_entry_affix_wins_over_the_dictionary_one() {
    let dir = storage(&["sensei-a.png", "loose.png"], Some("# D
- prefix: X_

## Fans
- term: sensei
- suffix: _fan
"));
    let rows = run(&dir, &[], Picks { group: true, ..Picks::default() });
    assert_eq!(names(&rows), [("loose.png", "X_loose.png"), ("sensei-a.png", "X_a_fan.png")]);
}

const REVIEW: &[&str] = &["100.WORK", "98.Rev"];

fn sorted_batch(tag: &str) -> (TempDir, Vec<PlannedFile>) {
    let dir = crate::test_support::work(tag);
    for f in ["Alpha Beta Gamma v1.pdf", "Alpha Beta Gamma v2.pdf", "Delta Sigma Omega v1.pdf", "Delta Sigma Omega v2.pdf"] {
        fs::write(dir.path().join("100.WORK/98.Rev").join(f), "x").unwrap();
    }
    let rows = plan(dir.path(), &rel(REVIEW), &[], Picks { sort: true, ..Picks::default() }).unwrap();
    assert!(rows.len() == 4 && rows.iter().all(|r| r.project.is_some()) && rows[0].project != rows[2].project, "{rows:?}");
    (dir, rows)
}

#[test]
fn projects_renamed_to_one_name_keep_every_file_and_can_be_undone() {
    let (dir, mut rows) = sorted_batch("plan-rename");
    let review = dir.path().join("100.WORK/98.Rev");
    for bad in ["Trip", "PJ_", "PJ_a/b"] {
        rows[0].project_name = Some(bad.to_string());
        assert!(apply(dir.path(), &rel(REVIEW), &rows).is_err(), "{bad}");
    }
    rows.iter_mut().for_each(|r| r.project_name = Some("PJ_My trip".to_string()));
    assert_eq!(apply(dir.path(), &rel(REVIEW), &rows).unwrap(), 4);
    assert!(review.join("PJ_My trip/Alpha Beta Gamma v1.pdf").is_file() && review.join("PJ_My trip-2/Delta Sigma Omega v2.pdf").is_file());
    crate::services::mutations::undo_project_sort(dir.path()).unwrap();
    assert!(rows.iter().all(|r| review.join(&r.file).is_file()) && !review.join("PJ_My trip").exists());
}

#[test]
fn a_project_sent_elsewhere_makes_one_worknode_and_a_refused_parent_moves_nothing() {
    let (dir, mut rows) = sorted_batch("plan-send");
    let send = |rows: &mut [PlannedFile], parent: &[&str]| {
        for r in rows.iter_mut().take(2) {
            r.folder = Some("elsewhere".to_string());
            r.target = Some([rel(parent), rel(&["PJ.*_My trip"])].concat());
            r.create = true;
        }
    };
    dir.mkdir("100.WORK/RES.WORK");
    crate::test_support::synced_yaml(dir.path());
    send(&mut rows, &["100.WORK", "RES.WORK"]);
    let refused = crate::test_support::reason(apply(dir.path(), &rel(REVIEW), &rows).unwrap_err());
    assert!(refused.contains("pick a node"), "{refused}");
    assert!(rows.iter().all(|r| dir.path().join("100.WORK/98.Rev").join(&r.file).is_file()));
    send(&mut rows, &["100.WORK", "02.B"]);
    assert_eq!(apply(dir.path(), &rel(REVIEW), &rows).unwrap(), 4);
    for r in &rows[..2] {
        assert!(dir.path().join("100.WORK/02.B/PJ.001_My-trip").join(&r.file).is_file());
    }
    assert!(dir.path().join("100.WORK/98.Rev").join(rows[2].project.as_ref().unwrap()).join(&rows[2].file).is_file());
}

// Two projects of the batch sent under one name to another node's review folder, where that name is already taken.
fn sent_to_review(dir: &TempDir, rows: &mut [PlannedFile], at: &str) -> std::path::PathBuf {
    dir.mkdir(&format!("{at}/PJ_Silkson"));
    fs::write(dir.path().join(at).join("PJ_Silkson").join(&rows[0].file), "old").unwrap();
    crate::test_support::synced_yaml(dir.path());
    for r in rows.iter_mut() {
        r.target = Some(at.split('/').chain(["PJ.*_Silkson"]).map(str::to_string).collect());
        r.folder = Some(format!("{at}/PJ.*_Silkson"));
        r.create = true;
        r.project_name = Some("PJ_Silkson".to_string());
    }
    dir.path().join(at)
}

fn assert_sent(review: &std::path::Path, rows: &[PlannedFile]) {
    assert!(rows.iter().all(|r| fs::read_to_string(review.join("PJ_Silkson-2").join(&r.file)).unwrap() == "x"));
    assert_eq!(fs::read_to_string(review.join("PJ_Silkson").join(&rows[0].file)).unwrap(), "old");
    assert!(!review.join("PJ_Silkson-3").exists() && review.join("PJ_Silkson-2/.ant/info.json").is_file());
}

#[test]
fn a_project_sent_into_a_review_folder_waits_there_without_a_number() {
    let (dir, mut rows) = sorted_batch("plan-review");
    let review = sent_to_review(&dir, &mut rows, "200.HOBBIES/REV.HOBBIES");
    assert_eq!(apply(dir.path(), &rel(REVIEW), &rows).unwrap(), 4);
    assert_sent(&review, &rows);
    assert_eq!(crate::test_support::yaml_type(dir.path(), &["200.HOBBIES", "REV.HOBBIES", "PJ_Silkson-2"]), "WKB");
}

#[test]
fn a_downloads_project_reaches_a_review_folder_too() {
    let (dir, mut rows) = sorted_batch("plan-review-downloads");
    let downloads = TempDir::new("plan-downloads");
    for r in &rows {
        fs::write(downloads.path().join(&r.file), "x").unwrap();
    }
    let review = sent_to_review(&dir, &mut rows, "100.WORK/02.B/REV.B");
    assert_eq!(downloads::apply(dir.path(), downloads.path(), &[], &rows).unwrap().changed, 4);
    assert_sent(&review, &rows);
    assert!(rows.iter().all(|r| !downloads.path().join(&r.file).exists()));
}

#[test]
fn a_project_keeps_its_owner_and_date_when_sent_elsewhere() {
    let dir = crate::test_support::work("plan-owner");
    for f in ["(25-10-29) [Ana] Alpha Beta Gamma v1.pdf", "(25-10-29) [Ana] Alpha Beta Gamma v2.pdf"] {
        fs::write(dir.path().join("100.WORK/98.Rev").join(f), "x").unwrap();
    }
    let mut rows = plan(dir.path(), &rel(REVIEW), &[], Picks { sort: true, ..Picks::default() }).unwrap();
    let group = crate::services::mutations::preview_project_groups(dir.path(), &rel(REVIEW)).unwrap().remove(0);
    assert!(group.owner.is_some() && group.created.is_some(), "{group:?}");
    let review = sent_to_review(&dir, &mut rows, "100.WORK/02.B/REV.B");
    apply(dir.path(), &rel(REVIEW), &rows).unwrap();
    let info = fs::read_to_string(review.join("PJ_Silkson-2/.ant/info.json")).unwrap();
    assert!(info.contains(&group.owner.unwrap()) && info.contains(&group.created.unwrap()), "{info}");
}

#[test]
fn a_refused_run_renames_nothing() {
    let (dir, mut rows) = sorted_batch("plan-refused");
    let plain = dir.path().join("100.WORK/04.Wkb");
    for r in &rows {
        fs::write(plain.join(&r.file), "x").unwrap();
    }
    rows.iter_mut().enumerate().for_each(|(i, r)| r.name = format!("new {i}.pdf"));
    assert!(apply(dir.path(), &rel(&["100.WORK", "04.Wkb"]), &rows).is_err());
    assert!(rows.iter().all(|r| plain.join(&r.file).is_file()));
    let review = dir.path().join("100.WORK/98.Rev");
    fs::write(review.join("New 3.pdf"), "other").unwrap();
    assert!(apply(dir.path(), &rel(REVIEW), &rows).is_err());
    assert!(rows.iter().all(|r| review.join(&r.file).is_file()));
}

#[test]
fn a_hand_made_project_takes_any_file_and_names_can_be_handed_on() {
    let (dir, mut rows) = sorted_batch("plan-by-hand");
    rows.truncate(2);
    (rows[0].name, rows[1].name) = (rows[1].file.clone(), "last.pdf".to_string());
    rows.iter_mut().for_each(|r| r.project = Some("PJ_Mine".to_string()));
    assert_eq!(apply(dir.path(), &rel(REVIEW), &rows).unwrap(), 4);
    let made = dir.path().join("100.WORK/98.Rev/PJ_Mine");
    assert!(made.join(&rows[0].name).is_file() && made.join("last.pdf").is_file());
}

#[test]
fn dot_and_temporary_files_are_left_alone() {
    let dir = storage(&[".gitignore", "~$a.docx", "b (1).png"], None);
    assert_eq!(names(&run(&dir, &[], Picks { reduce: true, remove_symbols: true, ..Picks::default() })).iter().map(|(f, _)| *f).collect::<Vec<_>>(), ["b (1).png"]);
}
