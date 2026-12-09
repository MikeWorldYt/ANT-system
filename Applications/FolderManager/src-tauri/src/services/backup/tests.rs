use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use super::*;
use crate::domain::config::{DATA_DIR, DB_FILENAME};
use crate::domain::error::FmError;
use crate::infra::storage::db::db_path;
use crate::infra::fs_safe::LOCK_FILE;
use crate::test_support::{academic, names, remove_db, TempDir};

const STAMP: &str = "26-10-24-09-05";

fn staged_copy(tag: &str) -> (TempDir, TempDir) {
    let dir = academic(tag);
    dir.mkdir("100.ACADEMIC/01.Math/.ant/debug");
    dir.mkdir("100.ACADEMIC/01.Math/98.Math/.ant");
    dir.mkdir("999.Settings/03.Backup/old/.ant");
    dir.mkdir("999.Settings/02.WALLPAPERS");
    fs::write(dir.path().join("999.Settings/02.WALLPAPERS/wall.jpg"), "photo").unwrap();
    fs::write(dir.path().join("100.ACADEMIC/01.Math/.ant/info.json"), "math").unwrap();
    fs::write(dir.path().join("100.ACADEMIC/01.Math/.ant/debug/log.log"), "x").unwrap();
    fs::write(dir.path().join("100.ACADEMIC/01.Math/98.Math/.ant/info.json"), "rev").unwrap();
    fs::write(dir.path().join("999.Settings/03.Backup/old/.ant/info.json"), "old").unwrap();
    fs::write(dir.path().join("999.Settings/00.Core/config.yaml"), "core").unwrap();
    fs::write(dir.path().join("999.Settings/00.Core").join(LOCK_FILE), "1").unwrap();
    let out = TempDir::new(&format!("{tag}-stage"));
    let skip = fs::canonicalize(dir.path().join("999.Settings/03.Backup")).unwrap();
    stage::stage(dir.path(), out.path(), &skip).unwrap();
    (dir, out)
}

#[test]
fn a_backup_holds_only_the_ant_data() {
    let (_dir, out) = staged_copy("backup-stage");
    let s = out.path();
    let conn = rusqlite::Connection::open(s.join(DATA_DIR).join(DB_FILENAME)).unwrap();
    let nodes: i64 = conn.query_row("SELECT count(*) FROM nodes", [], |r| r.get(0)).unwrap();
    assert!(nodes > 0);
    assert_eq!(fs::read_to_string(s.join("100.ACADEMIC/01.Math/.ant/info.json")).unwrap(), "math");
    assert!(s.join("100.ACADEMIC/01.Math/98.Math/.ant/info.json").is_file());
    assert!(s.join("999.Settings/00.Core/config.yaml").is_file());
    assert!(!s.join("100.ACADEMIC/01.Math/.ant/debug").exists());
    assert!(!s.join("999.Settings/03.Backup").exists());
    assert!(!s.join("999.Settings/02.WALLPAPERS").exists());
    assert!(!s.join("999.Settings/00.Core").join(LOCK_FILE).exists());
    assert!(!s.join("100.ACADEMIC/01.Math/01.Algebra").exists());
}

#[test]
fn a_restore_never_writes_user_files_an_older_zip_held_in_the_settings_folder() {
    let (dir, out) = staged_copy("backup-restore-legacy");
    let root = dir.path();
    fs::create_dir_all(out.path().join("999.Settings/02.WALLPAPERS")).unwrap();
    fs::write(out.path().join("999.Settings/02.WALLPAPERS/wall.jpg"), "old photo").unwrap();
    fs::write(out.path().join("999.Settings/02.WALLPAPERS/new.jpg"), "x").unwrap();
    stage::apply(root, out.path()).unwrap();
    assert_eq!(fs::read_to_string(root.join("999.Settings/02.WALLPAPERS/wall.jpg")).unwrap(), "photo");
    assert!(!root.join("999.Settings/02.WALLPAPERS/new.jpg").exists());
}

#[test]
fn restoring_brings_the_data_back_and_skips_missing_folders() {
    let (dir, out) = staged_copy("backup-restore");
    let root = dir.path();
    Store::open_or_create(root).unwrap().set_setting("hideDone", "true").unwrap();
    fs::write(root.join("100.ACADEMIC/01.Math/.ant/info.json"), "changed").unwrap();
    fs::remove_dir_all(root.join("100.ACADEMIC/01.Math/98.Math")).unwrap();
    fs::write(root.join("999.Settings/00.Core").join(LOCK_FILE), "held").unwrap();
    stage::apply(root, out.path()).unwrap();
    assert!(!settings(root).unwrap().contains_key("hideDone"));
    assert_eq!(fs::read_to_string(root.join("100.ACADEMIC/01.Math/.ant/info.json")).unwrap(), "math");
    assert!(!root.join("100.ACADEMIC/01.Math/98.Math").exists());
    assert_eq!(fs::read_to_string(root.join("999.Settings/00.Core").join(LOCK_FILE)).unwrap(), "held");
    assert!(stage::has_db(out.path()));
    fs::remove_file(out.path().join(DATA_DIR).join(DB_FILENAME)).unwrap();
    assert!(!stage::has_db(out.path()));
}

#[test]
fn scripts_and_programs_never_go_into_a_backup_or_back_out_of_one() {
    let (dir, out) = staged_copy("backup-runnable");
    let root = dir.path();
    let planted = ["100.ACADEMIC/01.Math/.ant/FM_Updater.bat", "999.Settings/00.Core/Tool.EXE"];
    for f in planted {
        fs::write(root.join(f), "x").unwrap();
        fs::write(out.path().join(f), "x").unwrap();
    }
    let again = TempDir::new("backup-runnable-again");
    stage::stage(root, again.path(), &fs::canonicalize(root.join("999.Settings/03.Backup")).unwrap()).unwrap();
    assert!(again.path().join("100.ACADEMIC/01.Math/.ant/info.json").is_file());
    assert!(planted.iter().all(|f| !again.path().join(f).exists()));
    planted.iter().for_each(|f| fs::remove_file(root.join(f)).unwrap());
    stage::apply(root, out.path()).unwrap();
    assert!(root.join("999.Settings/00.Core/config.yaml").is_file());
    assert!(planted.iter().all(|f| !root.join(f).exists()));
}

fn wal(root: &Path) -> PathBuf {
    db_path(root).with_file_name(format!("{DB_FILENAME}-wal"))
}

#[test]
fn a_failing_copy_leaves_the_wal_and_the_db_in_place() {
    let dir = academic("restore-copy");
    let root = dir.path();
    fs::write(wal(root), "committed pages").unwrap();
    let before = fs::read(db_path(root)).unwrap();
    let empty = TempDir::new("restore-copy-stage");
    assert!(stage::apply(root, empty.path()).is_err());
    assert_eq!(fs::read_to_string(wal(root)).unwrap(), "committed pages");
    assert_eq!(fs::read(db_path(root)).unwrap(), before);
}

#[test]
fn a_damaged_db_is_refused_before_the_wal_goes() {
    let dir = academic("restore-damaged");
    let root = dir.path();
    fs::write(wal(root), "committed pages").unwrap();
    let before = fs::read(db_path(root)).unwrap();
    let bad = TempDir::new("restore-damaged-stage");
    bad.mkdir(DATA_DIR);
    fs::write(bad.path().join(DATA_DIR).join(DB_FILENAME), "not a database ".repeat(512)).unwrap();
    assert!(stage::apply(root, bad.path()).is_err());
    assert_eq!(fs::read_to_string(wal(root)).unwrap(), "committed pages");
    assert_eq!(fs::read(db_path(root)).unwrap(), before);
    assert!(!names(&root.join(DATA_DIR)).iter().any(|n| n.contains("restore")));
}

#[test]
fn a_blocked_rename_puts_the_wal_back() {
    let (dir, out) = staged_copy("restore-blocked");
    let root = dir.path();
    remove_db(root);
    fs::create_dir(db_path(root)).unwrap();
    fs::write(wal(root), "committed pages").unwrap();
    assert!(stage::apply(root, out.path()).is_err());
    assert_eq!(fs::read_to_string(wal(root)).unwrap(), "committed pages");
    assert!(!names(&root.join(DATA_DIR)).iter().any(|n| n.contains("restore")));
}

#[test]
fn a_finished_restore_leaves_no_old_wal() {
    let (dir, out) = staged_copy("restore-wal");
    let root = dir.path();
    fs::write(wal(root), "stale pages").unwrap();
    stage::apply(root, out.path()).unwrap();
    assert!(!wal(root).exists());
    assert!(!names(&root.join(DATA_DIR)).iter().any(|n| n.contains("restore")));
    assert!(settings(root).is_ok());
}

fn leftovers(root: &Path) -> Vec<String> {
    [root.join(DATA_DIR), root.join("100.ACADEMIC/01.Math/.ant"), root.join("999.Settings/00.Core")]
        .iter().filter(|d| d.is_dir()).flat_map(|d| names(d)).filter(|n| n.contains(".restore-new-") || n.contains(".restore-old-")).collect()
}

#[test]
fn a_restore_failing_midway_renames_everything_back() {
    let (dir, out) = staged_copy("restore-midway");
    let root = dir.path();
    Store::open_or_create(root).unwrap().set_setting("hideDone", "true").unwrap();
    fs::write(root.join("100.ACADEMIC/01.Math/.ant/info.json"), "changed").unwrap();
    fs::write(wal(root), "committed pages").unwrap();
    let before = fs::read(db_path(root)).unwrap();
    let blocker = root.join("100.ACADEMIC/01.Math/.ant/info.json.restore-old-T");
    fs::write(&blocker, "in the way").unwrap();
    let err = stage::apply_tagged(root, out.path(), "T").unwrap_err();
    assert!(matches!(err, FmError::RolledBack { .. }), "{err:?}");
    assert_eq!(fs::read(db_path(root)).unwrap(), before);
    assert_eq!(fs::read_to_string(wal(root)).unwrap(), "committed pages");
    assert_eq!(fs::read_to_string(root.join("100.ACADEMIC/01.Math/.ant/info.json")).unwrap(), "changed");
    fs::remove_file(&blocker).unwrap();
    assert_eq!(leftovers(root), Vec::<String>::new());
    fs::remove_file(wal(root)).unwrap();
    assert_eq!(settings(root).unwrap().get("hideDone").map(String::as_str), Some("true"));
}

#[test]
fn a_restore_failing_while_copying_touches_nothing() {
    let (dir, out) = staged_copy("restore-copying");
    let root = dir.path();
    fs::remove_dir_all(root.join("999.Settings/00.Core")).unwrap();
    fs::write(root.join("100.ACADEMIC/01.Math/.ant/info.json"), "changed").unwrap();
    dir.mkdir("100.ACADEMIC/01.Math/.ant/info.json.restore-new-T");
    let before = fs::read(db_path(root)).unwrap();
    assert!(stage::apply_tagged(root, out.path(), "T").is_err());
    assert_eq!(fs::read(db_path(root)).unwrap(), before);
    assert_eq!(fs::read_to_string(root.join("100.ACADEMIC/01.Math/.ant/info.json")).unwrap(), "changed");
    assert!(!root.join("999.Settings/00.Core").exists());
    fs::remove_dir(root.join("100.ACADEMIC/01.Math/.ant/info.json.restore-new-T")).unwrap();
    assert_eq!(leftovers(root), Vec::<String>::new());
}

#[test]
fn a_restore_waits_for_the_lock_before_its_safety_backup() {
    let (dir, name) = zip_failing_to_apply("restore-lock");
    let root = dir.path();
    let held = crate::infra::fs_safe::StorageLock::acquire(root).unwrap();
    let err = restore_from(root, &root.join("backup"), &name, "26-10-24-09-06").unwrap_err().to_string();
    assert!(err.contains("retry"), "{err}");
    drop(held);
    assert!(!root.join("backup/26-10-24-09-06_ANT-fm-backup.zip").exists());
}

const GARBAGE: &str = "not a database ";

fn corrupt_files(root: &Path) -> Vec<String> {
    names(&root.join(DATA_DIR)).into_iter().filter(|name| name.contains(".corrupt-")).collect()
}

fn zip_failing_the_check(root: &Path, name: &str) {
    let bad = TempDir::new("bad-backup");
    bad.mkdir(DATA_DIR);
    fs::write(bad.path().join(DATA_DIR).join(DB_FILENAME), GARBAGE.repeat(512)).unwrap();
    fs::create_dir_all(root.join("backup")).unwrap();
    archive::compress(bad.path(), &root.join("backup").join(name)).unwrap();
}

// A folder where the backup holds a file stops the restore after its ant.db went in.
fn zip_failing_to_apply(tag: &str) -> (TempDir, String) {
    let (dir, out) = staged_copy(tag);
    fs::write(out.path().join("999.Settings/00.Core/blocked"), "x").unwrap();
    dir.mkdir("999.Settings/00.Core/blocked");
    dir.mkdir("backup");
    let name = format!("{STAMP}{SUFFIX}.zip");
    archive::compress(out.path(), &dir.path().join("backup").join(&name)).unwrap();
    (dir, name)
}

fn raise_version(root: &Path) {
    rusqlite::Connection::open(db_path(root)).unwrap().pragma_update(None, "user_version", 99).unwrap();
}

#[test]
fn a_restore_that_fails_after_the_safety_backup_names_it() {
    let (dir, name) = zip_failing_to_apply("restore-safety");
    let root = dir.path();
    let err = restore_from(root, &root.join("backup"), &name, "26-10-24-09-06").unwrap_err().to_string();
    assert!(err.contains("26-10-24-09-06_ANT-fm-backup.zip"), "{err}");
    assert!(settings(root).is_ok());
}

#[test]
fn a_backup_failing_the_check_makes_restore_latest_use_the_previous_one() {
    let dir = academic("backup-check-fallback");
    let root = dir.path();
    Store::open_or_create(root).unwrap().set_setting("backupFrequency", "week").unwrap();
    create(root, STAMP).unwrap();
    zip_failing_the_check(root, "26-10-25-09-05_ANT-fm-backup.zip");
    fs::write(db_path(root), GARBAGE.repeat(512)).unwrap();
    restore_latest(root, "26-10-26-09-05").unwrap();
    assert_eq!(settings(root).unwrap().get("backupFrequency").map(String::as_str), Some("week"));
    assert_eq!(corrupt_files(root), ["ant.db.corrupt-26-10-26-09-05"]);
}

#[test]
fn a_damaged_db_stays_in_place_when_no_backup_passes_the_check() {
    let dir = academic("backup-check-none");
    let root = dir.path();
    zip_failing_the_check(root, &format!("{STAMP}{SUFFIX}.zip"));
    fs::write(db_path(root), GARBAGE.repeat(512)).unwrap();
    let err = restore_latest(root, "26-10-26-09-05").unwrap_err().to_string();
    assert!(err.contains("not usable"), "{err}");
    assert_eq!(fs::read_to_string(db_path(root)).unwrap(), GARBAGE.repeat(512));
    assert_eq!(corrupt_files(root), Vec::<String>::new());
}

#[test]
fn a_newer_db_is_not_set_aside_by_a_failed_restore() {
    let (dir, name) = zip_failing_to_apply("restore-newer");
    let root = dir.path();
    raise_version(root);
    let before = fs::read(db_path(root)).unwrap();
    let err = restore_from(root, &root.join("backup"), &name, "26-10-24-09-06").unwrap_err().to_string();
    assert!(err.contains("newer version"), "{err}");
    assert_eq!(fs::read(db_path(root)).unwrap(), before);
    assert_eq!(corrupt_files(root), Vec::<String>::new());

    let bad = format!("26-10-25-09-05{SUFFIX}.zip");
    zip_failing_the_check(root, &bad);
    assert!(restore_from(root, &root.join("backup"), &bad, "26-10-24-09-06").is_err());
    assert_eq!(fs::read(db_path(root)).unwrap(), before);
    assert_eq!(corrupt_files(root), Vec::<String>::new());
}

#[test]
fn a_locked_db_is_not_set_aside_by_a_failed_restore() {
    let (dir, name) = zip_failing_to_apply("restore-locked");
    let root = dir.path();
    let holder = rusqlite::Connection::open(db_path(root)).unwrap();
    holder.execute_batch("PRAGMA locking_mode = EXCLUSIVE; BEGIN EXCLUSIVE;").unwrap();
    assert!(restore_from(root, &root.join("backup"), &name, "26-10-24-09-06").is_err());
    holder.execute_batch("COMMIT;").unwrap();
    drop(holder);
    assert!(db_path(root).is_file());
    assert_eq!(corrupt_files(root), Vec::<String>::new());
    assert!(settings(root).is_ok());
}

const SHARE: &str = r"\\ant-test.invalid\share";

fn folder_setting(folder: &str) -> HashMap<String, String> {
    HashMap::from([("backupFolder".to_string(), folder.to_string())])
}

#[cfg(windows)]
#[test]
fn a_share_from_a_foreign_db_is_refused_before_anything_touches_it() {
    let dir = academic("backup-foreign");
    let root = dir.path();
    let refused = chosen_dir(root, &folder_setting(SHARE), |_| Ok(false)).unwrap_err().to_string();
    assert!(refused.contains("not set on this computer"), "{refused}");
    let mut store = Store::open_or_create(root).unwrap();
    store.set_setting("backupFolder", SHARE).unwrap();
    store.set_setting("backupAuto", "true").unwrap();
    drop(store);
    for err in [create(root, STAMP).unwrap_err(), if_due(root, STAMP).unwrap_err()] {
        assert!(err.to_string().contains("not set on this computer"), "{err}");
    }
    assert!(list(root).is_err());
    assert!(!settings(root).unwrap().contains_key("backupLast"));
}

#[cfg(windows)]
#[test]
fn a_share_listed_on_this_machine_and_a_local_folder_keep_working() {
    let dir = TempDir::new("backup-confirmed");
    let file = dir.path().join("data/list.txt");
    assert!(!confirmed::listed(&file, SHARE).unwrap());
    confirmed::add(&file, SHARE).unwrap();
    confirmed::add(&file, SHARE).unwrap();
    confirmed::add(&file, r"\\other.invalid\share").unwrap();
    assert!(confirmed::listed(&file, SHARE).unwrap());
    assert!(!confirmed::listed(&file, r"\\ant-test.invalid\share\sub").unwrap());
    assert_eq!(fs::read_to_string(&file).unwrap().lines().count(), 2);
    let is_confirmed = |folder: &str| confirmed::listed(&file, folder);
    assert_eq!(chosen_dir(dir.path(), &folder_setting(SHARE), is_confirmed).unwrap(), PathBuf::from(SHARE));
    let unasked = |_: &str| -> R<bool> { panic!("a local folder needs no confirmation") };
    assert_eq!(chosen_dir(dir.path(), &folder_setting(r"D:\Backups"), unasked).unwrap(), PathBuf::from(r"D:\Backups"));
}

#[test]
fn backup_names_follow_the_pattern() {
    assert!(valid_name("26-10-24-09-05_ANT-fm-backup.zip"));
    assert!(valid_name("26-10-24-09-05_ANT-fm-backup_12.zip"));
    assert!(!valid_name("26-10-24-09-05_ANT-fm-backup"));
    assert!(!valid_name("26-10-24-09-05_ANT-fm-backup_.zip"));
    assert!(!valid_name("26-10-24-09-05_ANT-fm-backup_2x.zip"));
    assert!(!valid_name("../26-10-24-09-05_ANT-fm-backup.zip"));
    assert!(!valid_name("26-10-24-09_ANT-fm-backup.zip"));
}

#[test]
fn a_clashing_name_gets_a_numeric_suffix() {
    let dir = TempDir::new("backup-name");
    let first = free_zip(dir.path(), STAMP);
    assert!(first.ends_with("26-10-24-09-05_ANT-fm-backup.zip"));
    fs::write(&first, "").unwrap();
    let second = free_zip(dir.path(), STAMP);
    assert!(second.ends_with("26-10-24-09-05_ANT-fm-backup_2.zip"));
    fs::write(&second, "").unwrap();
    assert!(free_zip(dir.path(), STAMP).ends_with("26-10-24-09-05_ANT-fm-backup_3.zip"));
}

#[test]
fn listing_shows_matching_zips_newest_first() {
    let dir = academic("backup-list");
    assert!(list(dir.path()).unwrap().is_empty());
    dir.mkdir("999.Settings/03.Backup/26-10-25-00-00_ANT-fm-backup.zip");
    let names = ["26-10-24-09-05_ANT-fm-backup.zip", "26-10-26-09-05_ANT-fm-backup.zip", "26-10-24-09-05_ANT-fm-backup_2.zip", "notes.zip"];
    for name in names {
        fs::write(dir.path().join("999.Settings/03.Backup").join(name), "").unwrap();
    }
    let listed: Vec<String> = list(dir.path()).unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(listed, ["26-10-26-09-05_ANT-fm-backup.zip", "26-10-24-09-05_ANT-fm-backup_2.zip", "26-10-24-09-05_ANT-fm-backup.zip"]);
}

#[test]
fn new_backups_use_the_root_backup_folder_and_the_staging_skips_it_with_the_lock() {
    let dir = academic("backup-root-dir");
    let root = dir.path();
    assert_eq!(default_dir(root), root.join("backup"));
    dir.mkdir("backup/old/.ant");
    fs::write(root.join("backup/old/.ant/info.json"), "old").unwrap();
    fs::write(root.join(DATA_DIR).join(LOCK_FILE), "1").unwrap();
    fs::write(root.join(DATA_DIR).join("lnk-favorites.json"), "[]").unwrap();
    let out = TempDir::new("backup-root-dir-stage");
    stage::stage(root, out.path(), &fs::canonicalize(root.join("backup")).unwrap()).unwrap();
    assert!(out.path().join(DATA_DIR).join("lnk-favorites.json").is_file());
    assert!(!out.path().join(DATA_DIR).join(LOCK_FILE).exists() && !out.path().join("backup").exists());
    fs::write(root.join("backup/26-10-26-09-05_ANT-fm-backup.zip"), "").unwrap();
    dir.mkdir("999.Settings/03.Backup");
    fs::write(root.join("999.Settings/03.Backup/26-10-27-09-05_ANT-fm-backup.zip"), "").unwrap();
    let listed: Vec<String> = list(root).unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(listed, ["26-10-27-09-05_ANT-fm-backup.zip", "26-10-26-09-05_ANT-fm-backup.zip"]);
}

#[test]
fn restore_rejects_names_outside_the_backup_folder() {
    let dir = academic("backup-reject");
    let backups = dir.path().join("999.Settings/03.Backup");
    fs::create_dir_all(&backups).unwrap();
    fs::write(dir.path().join("999.Settings/26-10-24-09-05_ANT-fm-backup.zip"), "").unwrap();
    assert!(backup_zip(&backups, "../26-10-24-09-05_ANT-fm-backup.zip").is_err());
    assert!(backup_zip(&backups, "26-10-24-09-05_ANT-fm-backup.zip").is_err());
    assert!(restore(dir.path(), "..\\x.zip", STAMP).is_err());
    assert!(restore(dir.path(), "26-10-24-09-05_ANT-fm-backup.zip", "bad").is_err());
    fs::write(backups.join("26-10-24-09-05_ANT-fm-backup.zip"), "").unwrap();
    assert!(backup_zip(&backups, "26-10-24-09-05_ANT-fm-backup.zip").is_ok());
}

#[test]
fn a_zip_cut_short_never_takes_its_final_name_and_a_stale_part_does_not_block_the_next() {
    let dir = TempDir::new("backup-part");
    let zip = dir.path().join(format!("{STAMP}{SUFFIX}.zip"));
    let cut = write_zip(&zip, |part| {
        fs::write(part, "half").unwrap();
        Err(fail("disk full".to_string()))
    });
    assert!(cut.is_err());
    assert_eq!(names(dir.path()), Vec::<String>::new());
    let stale = dir.path().join(format!("{STAMP}{SUFFIX}.zip.part"));
    fs::write(&stale, "killed").unwrap();
    assert!(entries(dir.path()).unwrap().is_empty());
    write_zip(&zip, |part| {
        assert_eq!(part, stale);
        assert!(!part.exists());
        fs::write(part, "whole").map_err(|e| fail(e.to_string()))
    })
    .unwrap();
    assert_eq!(fs::read_to_string(&zip).unwrap(), "whole");
    assert_eq!(names(dir.path()), [format!("{STAMP}{SUFFIX}.zip")]);
}

#[test]
fn create_goes_through_the_part_name() {
    let dir = academic("backup-create-part");
    let root = dir.path();
    let part = format!("backup/{STAMP}{SUFFIX}.zip.part");
    dir.mkdir(&part);
    assert!(create(root, STAMP).is_err());
    assert!(!root.join(format!("backup/{STAMP}{SUFFIX}.zip")).exists());
    fs::remove_dir(root.join(&part)).unwrap();
    let zip = create(root, STAMP).unwrap();
    assert_eq!(names(&root.join("backup")), [zip.file_name().unwrap().to_string_lossy().into_owned()]);
}

#[test]
fn a_truncated_newest_zip_makes_restore_latest_use_the_previous_one() {
    let dir = academic("backup-truncated");
    let root = dir.path();
    Store::open_or_create(root).unwrap().set_setting("backupFrequency", "week").unwrap();
    let good = create(root, STAMP).unwrap();
    let bytes = fs::read(&good).unwrap();
    fs::write(good.with_file_name("26-10-25-09-05_ANT-fm-backup.zip"), &bytes[..bytes.len() / 2]).unwrap();
    remove_db(root);
    restore_latest(root, "26-10-26-09-05").unwrap();
    assert_eq!(settings(root).unwrap().get("backupFrequency").map(String::as_str), Some("week"));
    assert_eq!(names(&root.join("backup")).len(), 2);
}

#[test]
#[ignore = "starts PowerShell or zip"]
fn a_zip_backup_round_trips_and_leaves_a_safety_backup() {
    let dir = academic("backup-zip");
    let zip = create(dir.path(), STAMP).unwrap();
    assert!(zip.is_file());
    assert!(settings(dir.path()).unwrap().contains_key("backupLast"));
    Store::open_or_create(dir.path()).unwrap().set_setting("hideDone", "true").unwrap();
    let name = zip.file_name().unwrap().to_string_lossy().into_owned();
    restore(dir.path(), &name, "26-10-24-09-06").unwrap();
    assert!(!settings(dir.path()).unwrap().contains_key("hideDone"));
    assert_eq!(list(dir.path()).unwrap().len(), 2);
    assert!(!dir.path().join("999.Settings/03.Backup/.26-10-24-09-06_restore").exists());
}

fn age(path: &Path, hours: u64) {
    let mut options = fs::OpenOptions::new();
    options.write(true);
    // Windows needs a write handle, and backup semantics to open a directory at all
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, 0x0200_0000);
    let file = options.open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(hours * 3600)).unwrap();
}

#[test]
fn old_leftovers_of_killed_runs_are_swept_and_nothing_else() {
    let dir = TempDir::new("backup-sweep");
    let root = dir.path();
    dir.mkdir(&format!(".{STAMP}_staging/100.ACADEMIC"));
    dir.mkdir(&format!(".{STAMP}_restore"));
    dir.mkdir(".26-10-25-09-05_staging");
    dir.mkdir("notes/.ant");
    dir.mkdir(".other_staging");
    for name in [format!("{STAMP}{SUFFIX}.zip.part"), format!("{STAMP}{SUFFIX}_2.zip.part"), format!("{STAMP}{SUFFIX}.zip"), "movie.zip.part".to_string(), format!("{STAMP}_staging")] {
        fs::write(root.join(name), "x").unwrap();
    }
    for name in [format!(".{STAMP}_staging"), format!(".{STAMP}_restore"), format!("{STAMP}{SUFFIX}.zip.part"), format!("{STAMP}{SUFFIX}_2.zip.part"), format!("{STAMP}{SUFFIX}.zip"), "movie.zip.part".to_string(), ".other_staging".to_string()] {
        age(&root.join(name), 2);
    }
    sweep::clear_leftovers(root, sweep::STALE_AFTER).unwrap();
    assert_eq!(names(root), [".26-10-25-09-05_staging", ".other_staging", "26-10-24-09-05_ANT-fm-backup.zip", "26-10-24-09-05_staging", "movie.zip.part", "notes"]);
}

#[test]
fn a_create_sweeps_the_leftovers_a_killed_run_left_in_the_backup_folder() {
    let dir = academic("backup-create-sweep");
    let root = dir.path();
    dir.mkdir(&format!("backup/.26-10-23-09-05_staging/100.ACADEMIC"));
    fs::write(root.join(format!("backup/26-10-23-09-05{SUFFIX}.zip.part")), "half").unwrap();
    age(&root.join("backup/.26-10-23-09-05_staging"), 2);
    age(&root.join(format!("backup/26-10-23-09-05{SUFFIX}.zip.part")), 2);
    let zip = create(root, STAMP).unwrap();
    assert_eq!(names(&root.join("backup")), [zip.file_name().unwrap().to_string_lossy().into_owned()]);
}

#[test]
fn only_the_newest_backups_are_kept_and_the_new_one_always_stays() {
    let dir = academic("backup-keep");
    let root = dir.path();
    dir.mkdir("backup");
    let zips = ["26-10-20-09-05", "26-10-21-09-05", "26-10-22-09-05", "26-10-26-09-05"].map(|s| format!("{s}{SUFFIX}.zip"));
    zips.iter().for_each(|n| fs::write(root.join("backup").join(n), "").unwrap());
    fs::write(root.join("backup/notes.zip"), "").unwrap();
    assert_eq!(keep_count(&HashMap::new()), DEFAULT_KEEP);
    assert_eq!(keep_count(&HashMap::from([("backupKeep".to_string(), "2".to_string())])), 2);
    assert_eq!(keep_count(&HashMap::from([("backupKeep".to_string(), "0".to_string())])), DEFAULT_KEEP);
    Store::open_or_create(root).unwrap().set_setting("backupKeep", "3").unwrap();
    let zip = create(root, STAMP).unwrap();
    assert_eq!(names(&root.join("backup")), ["26-10-22-09-05_ANT-fm-backup.zip", "26-10-24-09-05_ANT-fm-backup.zip", "26-10-26-09-05_ANT-fm-backup.zip", "notes.zip"]);
    assert!(zip.is_file());
}
