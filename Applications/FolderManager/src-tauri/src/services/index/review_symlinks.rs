// Decides which 998.Review links are the app's: symlinks on systems without .lnk files, and the target rules both share.
#[cfg(not(windows))]
use std::fs;
#[cfg(not(windows))]
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use crate::domain::names::support_kind;

pub(super) fn names_review(target: &Path) -> bool {
    target.file_name().is_some_and(|name| support_kind(&name.to_string_lossy()) == Some("REV"))
}

// A link into 998.Review itself may be the user's own, so only targets elsewhere in the storage count.
pub(super) fn targets_storage(root: &Path, review_dir: &Path, target: &Path) -> bool {
    let resolved = normalize(&review_dir.join(target));
    let root = normalize(root);
    resolved != root && resolved.starts_with(&root) && !resolved.starts_with(normalize(review_dir))
}

// The app only ever links review folders, so any other symlink is the user's, even one into the storage.
#[cfg(any(test, not(windows)))]
pub(super) fn is_app_link(root: &Path, review_dir: &Path, target: &Path) -> bool {
    names_review(target) && targets_storage(root, review_dir, target)
}

// The target is read without following it, so a dangling link to a renamed or moved folder is still recognized.
#[cfg(not(windows))]
pub(super) fn is_app_symlink(root: &Path, review_dir: &Path, link: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(link) {
        Ok(meta) if meta.file_type().is_symlink() => fs::read_link(link)
            .map(|target| is_app_link(root, review_dir, &target))
            .map_err(|e| format!("Could not read link {}: {e}", link.display())),
        Ok(_) => Ok(false),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("Could not inspect {}: {e}", link.display())),
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_storage_accepts_only_links_into_the_storage() {
        let root = Path::new("/st");
        let review = root.join("998.Review");
        assert!(targets_storage(root, &review, Path::new("/st/100.A/98.A")));
        assert!(targets_storage(root, &review, Path::new("../100.A/01.B/98.B")));
        assert!(targets_storage(root, &review, Path::new("/st/./gone/../100.A/98.A")));
        assert!(!targets_storage(root, &review, Path::new("/home/user/notes")));
        assert!(!targets_storage(root, &review, Path::new("../../st2/98.A")));
        assert!(!targets_storage(root, &review, Path::new("../../../../st/../etc")));
        assert!(!targets_storage(root, &review, Path::new("..")));
        assert!(!targets_storage(root, &review, Path::new("notes.txt")));
        assert!(!targets_storage(root, &review, Path::new("/st/998.Review/x")));
    }

    #[test]
    fn only_a_link_to_a_review_folder_of_the_storage_is_the_apps() {
        let root = Path::new("/st");
        let review = root.join("998.Review");
        for ours in ["/st/100.A/REV.A", "/st/100.A/98.A", "../100.A/01.Gone/REV.Gone"] {
            assert!(is_app_link(root, &review, Path::new(ours)), "{ours}");
        }
        for theirs in ["/st/100.A/report.pdf", "/st/100.A", "/elsewhere/REV.A", "../../st2/REV.A", "REV.mine"] {
            assert!(!is_app_link(root, &review, Path::new(theirs)), "{theirs}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn rebuild_removes_only_the_apps_symlinks() {
        use std::os::unix::fs::symlink;

        use crate::services::index::review_index::rebuild_with;
        use crate::test_support::{storage, yaml};

        let dir = storage("review-unix", &["998.Review", "100.A/REV.A"], "100.A: {type: NODE-L1}\n");
        let review = dir.path().join("998.Review");
        symlink(dir.path().join("100.A/REV.A"), review.join("100.A")).unwrap();
        symlink(dir.path().join("100.A/REV.Gone"), review.join("dangling")).unwrap();
        symlink(dir.path().join("100.A/report.pdf"), review.join("mine")).unwrap();
        symlink("/tmp", review.join("elsewhere")).unwrap();
        fs::write(review.join("notes.txt"), "").unwrap();

        let failures = rebuild_with(dir.path(), &yaml(dir.path()), |_| Vec::new());
        assert!(failures.is_empty(), "{failures:?}");
        let mut left: Vec<String> = fs::read_dir(&review)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["elsewhere", "mine", "notes.txt"]);
    }
}
