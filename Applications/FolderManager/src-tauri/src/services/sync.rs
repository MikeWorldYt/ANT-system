// Daily headless refresh that keeps the stored tree in step with folders changed outside the app.
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::domain::model::Copies;
use crate::domain::error::R;
use crate::infra::storage::changes;
use crate::infra::storage::db::db_path;
use crate::services::backup;
use crate::services::index::review_index;
use crate::services::scheduler::{self, Task};
use crate::services::snapshot::snapshot_data;

pub(crate) const TASK: Task = Task { name: "ANT System Manager Sync", flag: "--sync", start: "12:30", what: "sync" };

pub(crate) const WATCH_TASK: Task = Task { name: "ANT System Manager Watch", flag: "--watch", start: "", what: "watch" };

// Both tasks are always attempted so a failure of one never leaves the other stale.
pub fn apply(on: bool, root: &Path) -> R<()> {
    let sync = scheduler::apply(&TASK, on.then_some("DAILY"), root);
    let watch = scheduler::apply_logon(&WATCH_TASK, on, root);
    // Without this the watcher already running in the host would keep watching until the next logon.
    let live = if on { crate::services::watch::rejoin(root) } else { crate::services::watch::leave(root) };
    if let Err(e) = live {
        crate::log_error!("The running watcher of {} was not updated: {e}", root.display());
    }
    sync.and(watch)
}

// The old watcher ends by itself when its root is gone; a switched storage keeps its own, so only the new root gets one.
pub fn follow_root(root: &Path) {
    if !backup::settings(root).is_ok_and(|s| watch_on(&s)) {
        return;
    }
    if let Err(e) = scheduler::start_now(&WATCH_TASK, root) {
        crate::log_error!("The watcher of {} was not started: {e}", root.display());
    }
}

fn watch_on(settings: &HashMap<String, String>) -> bool {
    settings.get("watchExternal").is_none_or(|v| v != "false")
}

// The daily run also moves the logon task, which fires only at the next logon.
fn migrate(root: &Path) -> R<()> {
    let sync = scheduler::migrate(&TASK, "DAILY", root);
    let watch = scheduler::migrate_logon(&WATCH_TASK, root);
    sync.and(watch)
}

fn sync(root: &Path) -> R<()> {
    // A rebuilt db would look healthy and hide the recovery prompt.
    if !db_path(root).is_file() {
        crate::log_error!("Sync skipped: {} has no ant.db", root.display());
        return Ok(());
    }
    // The synced tree comes back from the snapshot, and its save flag says whether ant.db moved, so the tree is read once.
    let (tree, after) = snapshot_data(root, Copies::Ignore, true)?;
    for failure in review_index::rebuild(root, &after) {
        crate::log_error!("Review index: {failure}");
    }
    // The sync does not know which levels it changed, so an open window rescans.
    if tree.yaml_changed {
        if let Err(e) = changes::record(root, &[], true) {
            crate::log_error!("The open Folder Manager was not told about the sync: {e}");
        }
    }
    Ok(())
}

// A storage that was moved or deleted is left alone; its task is stale, not broken.
pub fn run_headless(start: Option<OsString>) -> i32 {
    let Some(path) = start.map(PathBuf::from) else {
        eprintln!("--sync needs the path of an ANT storage");
        return 1;
    };
    if !path.is_dir() {
        return 0;
    }
    let Some(root) = crate::infra::scan::find_root(&path) else {
        eprintln!("{} is not an ANT storage", path.display());
        return 1;
    };
    if let Err(e) = migrate(&root) {
        crate::log_error!("Scheduled sync not moved: {e}");
    }
    match sync(&root) {
        Ok(()) => 0,
        Err(e) => {
            crate::log_error!("Sync failed: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::tree::tree_store;
    use crate::test_support::{rel, remove_db, work, TempDir};

    #[test]
    fn schtasks_arguments_run_the_sync_daily() {
        let root = Path::new("D:/My Storage");
        let args = scheduler::args(&TASK, Some("DAILY"), Path::new("C:/App/fm.exe"), root);
        let name = scheduler::task_name(&TASK, root);
        let expected = ["/Create", "/F", "/SC", "DAILY", "/TN", &name, "/TR"];
        assert_eq!(args[..7], expected);
        assert_eq!(args[7], "\"C:/App/fm.exe\" --sync \"D:/My Storage\"");
        assert_eq!(args[8..], ["/ST", "12:30"]);
        let off = scheduler::args(&TASK, None, Path::new("a"), root);
        assert_eq!(off, ["/Delete", "/F", "/TN", &name]);
    }

    #[test]
    fn only_a_storage_with_the_watch_switch_off_gets_no_watcher() {
        let settings = |v: Option<&str>| v.map(|v| ("watchExternal".to_string(), v.to_string())).into_iter().collect();
        assert!(watch_on(&settings(Some("true"))) && watch_on(&settings(None)));
        assert!(!watch_on(&settings(Some("false"))));
    }

    #[test]
    fn the_watch_task_runs_at_logon_with_no_time_limit() {
        let xml = scheduler::logon_xml(&WATCH_TASK, "PC\\Ana", Path::new("C:/App/fm.exe"), Path::new("D:/My Storage & Co"));
        assert!(xml.contains("<LogonTrigger>"));
        assert!(!xml.contains("<CalendarTrigger>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(xml.contains("<Hidden>true</Hidden>"));
        assert_eq!(xml.matches("<UserId>PC\\Ana</UserId>").count(), 2);
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(xml.contains("<RunLevel>LeastPrivilege</RunLevel>"));
        assert!(xml.contains("<Command>C:/App/fm.exe</Command>"));
        assert!(xml.contains("<Arguments>--watch \"D:/My Storage &amp; Co\"</Arguments>"));
    }

    #[test]
    fn a_storage_without_its_db_is_skipped_and_the_db_stays_absent() {
        let dir = work("sync-no-db");
        remove_db(dir.path());
        dir.mkdir("100.WORK/06.New");
        assert_eq!(run_headless(Some(dir.path().into())), 0);
        assert!(!db_path(dir.path()).exists());
    }

    #[test]
    fn a_missing_storage_is_skipped_and_an_existing_one_is_synced() {
        let gone = TempDir::new("sync-gone");
        assert_eq!(run_headless(Some(gone.path().join("Moved").into())), 0);
        assert_eq!(run_headless(Some(gone.path().into())), 1);
        assert_eq!(run_headless(None), 1);
        let dir = work("sync-run");
        dir.mkdir("100.WORK/06.New");
        assert_eq!(run_headless(Some(dir.path().into())), 0);
        let data = tree_store::load(dir.path()).unwrap();
        assert!(tree_store::get_node(&data, &rel(&["100.WORK", "06.New"])).is_some());
    }

    #[test]
    fn a_sync_that_changed_the_tree_asks_an_open_window_to_rescan() {
        let dir = work("sync-signal");
        sync(dir.path()).unwrap();
        let quiet = changes::read(dir.path()).unwrap();
        dir.mkdir("100.WORK/06.New");
        sync(dir.path()).unwrap();
        let log = changes::read(dir.path()).unwrap();
        assert_eq!(log.len(), quiet.len() + 1);
        assert!(log.last().is_some_and(|e| e.rescan && e.levels.is_empty()));
        let synced = tree_store::load(dir.path()).unwrap();
        assert!(tree_store::get_node(&synced, &rel(&["100.WORK", "06.New"])).is_some());
        sync(dir.path()).unwrap();
        assert_eq!(changes::read(dir.path()).unwrap(), log);
        assert_eq!(tree_store::load(dir.path()).unwrap(), synced);
    }

    #[test]
    fn a_folder_gone_from_disk_stays_in_the_index_and_asks_no_rescan() {
        let dir = work("sync-ghost");
        dir.mkdir("100.WORK/06.New");
        sync(dir.path()).unwrap();
        let log = changes::read(dir.path()).unwrap();
        let synced = tree_store::load(dir.path()).unwrap();
        std::fs::remove_dir_all(dir.path().join("100.WORK/06.New")).unwrap();
        sync(dir.path()).unwrap();
        assert_eq!(changes::read(dir.path()).unwrap(), log);
        assert_eq!(tree_store::load(dir.path()).unwrap(), synced);
    }
}
