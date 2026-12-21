// Throwaway storages and tree readers shared by the unit tests of every module.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_yaml::Mapping;

use crate::domain::error::R;
use crate::services::mutations::{delete_node, Mutation};
use crate::services::tree::tree_store::{get_type, load, save, sync};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("fm-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn mkdir(&self, rel: &str) {
        std::fs::create_dir_all(self.0.join(rel)).unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn rel(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| s.to_string()).collect()
}

pub fn remove_db(root: &Path) {
    fs::remove_file(crate::infra::storage::db::db_path(root)).unwrap();
}

// A storage root inside `dir`, recognised by its 999.Settings folder.
pub fn storage_in(dir: &TempDir, name: &str) -> PathBuf {
    let root = dir.path().join(name);
    fs::create_dir_all(root.join("999.Settings")).unwrap();
    root
}

pub fn storage(tag: &str, dirs: &[&str], yaml: &str) -> TempDir {
    let dir = TempDir::new(tag);
    dir.mkdir("999.Settings/00.Core");
    for d in dirs {
        dir.mkdir(d);
    }
    save(dir.path(), &serde_yaml::from_str::<Mapping>(yaml).unwrap()).unwrap();
    dir
}

pub fn names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

pub fn yaml(dir: &Path) -> Mapping {
    load(dir).unwrap()
}

// The stored tree after a sync with the folders on disk, saved back as a refresh would.
pub fn synced_yaml(dir: &Path) -> Mapping {
    let mut data = yaml(dir);
    sync(dir, &mut data).unwrap();
    save(dir, &data).unwrap();
    data
}

pub fn yaml_type(dir: &Path, parts: &[&str]) -> String {
    get_type(&yaml(dir), &rel(parts))
}

// Holding ant.db open for read only keeps loads working but makes the save fail after the disk changes.
#[cfg(windows)]
pub fn break_tree_save(dir: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 0x1;
    fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(crate::infra::storage::db::db_path(dir)).unwrap()
}

const ACADEMIC: &str = "100.ACADEMIC:\n  type: NODE-L1\n  01.Math:\n    type: NODE-L2\n    status: done\n    \
    98.Math: {type: REV-L2}\n    90.Math: {type: RES}\n    01.Algebra: {type: NODE-L3}\n  \
    02.Bio:\n    type: NODE-L2\n  02.Gone:\n    type: NODE-L2\n  03.Ghost:\n    type: NODE-L2\n";
const ACADEMIC_DIRS: &[&str] = &[
    "100.ACADEMIC/01.Math/98.Math",
    "100.ACADEMIC/01.Math/90.Math",
    "100.ACADEMIC/01.Math/01.Algebra",
    "100.ACADEMIC/02.Bio",
];

pub fn academic(tag: &str) -> TempDir {
    storage(tag, ACADEMIC_DIRS, ACADEMIC)
}

const NODES: &str = "100.WORK:\n  type: NODE-L1\n  01.A:\n    type: NODE-L2\n    01.Keep: {type: NODE-L3}\n  \
    02.B:\n    type: NODE-L2\n  03.C:\n    type: NODE-L2\n  04.Wkb:\n    type: WKB\n  \
    05.Ghost:\n    type: NODE-L2\n  98.Rev:\n    type: REV-L2\n";
const NODE_DIRS: &[&str] =
    &["100.WORK/01.A/01.Keep", "100.WORK/02.B", "100.WORK/03.C", "100.WORK/04.Wkb", "100.WORK/98.Rev"];

pub fn work(tag: &str) -> TempDir {
    storage(tag, NODE_DIRS, NODES)
}

// False where Windows refuses the junction, so the test can skip.
#[cfg(windows)]
pub fn junction(link: &Path, target: &Path) -> bool {
    crate::platform::windows::system::system_command("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target).output().is_ok_and(|o| o.status.success())
}

pub fn ok_recycle(path: &Path) -> Result<(), String> {
    fs::remove_dir_all(path).map_err(|e| e.to_string())
}

// Stands in for the Recycle Bin, which the command layer calls under the storage lock.
pub fn delete_with(
    root: &Path,
    rel: &[String],
    expect_ghost: bool,
    confirm: bool,
    recycle: impl FnOnce(&Path) -> Result<(), String>,
) -> R<Mutation> {
    delete_node(root, rel, expect_ghost, confirm, recycle)
}

pub fn reason(err: crate::domain::error::FmError) -> String {
    match err {
        crate::domain::error::FmError::InvalidPath { reason, .. } => reason,
        other => panic!("{other:?}"),
    }
}

// Legacy storage with workboard metadata in folder names; returns the storage and each legacy folder's relative path.
pub fn legacy_workboard_storage(tag: &str) -> (TempDir, Vec<Vec<String>>) {
    let dir = TempDir::new(tag);
    dir.mkdir("999.Settings/00.Core");
    let base = dir.path().to_string_lossy().len() + "/100.WORK/01.Foo/".len();
    let pad = "Long-".repeat(250usize.saturating_sub(base + 40) / 5);
    let legacy = [
        "100.WORK/PJ.145_(25-11-14) Plans [Holder-A]_DOC_Some Project Name".to_string(),
        "100.WORK/PJ.146_(25-11-15) Plans_DOC_No Holder Project".to_string(),
        "100.WORK/01.Foo/PJ.147_(25-11-16) Notes [Holder-B]_DOC_Nested Project".to_string(),
        "100.WORK/PJ.148_(25-11-17) Plans [Holder-C]_DOC_Some-Project-Name".to_string(),
        format!("100.WORK/01.Foo/PJ.149_(25-11-18) Plans [Holder-A]_DOC_{pad}"),
    ];
    for l in &legacy {
        dir.mkdir(l);
        std::fs::write(dir.path().join(l).join("notes.txt"), "Sample content").unwrap();
    }
    dir.mkdir("100.WORK/PJ.150_New-Shape-Project");
    dir.mkdir("100.WORK/01.Foo/PJ.151_Another-New-Project");
    let rels = legacy.iter().map(|l| l.split('/').map(String::from).collect()).collect();
    (dir, rels)
}
