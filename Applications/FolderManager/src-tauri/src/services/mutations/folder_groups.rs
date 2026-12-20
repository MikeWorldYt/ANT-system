// Moves the files of a review folder into plain subfolders, as the dictionary groups them, creating the ones missing.
use std::collections::BTreeSet;
use std::path::Path;

use serde_yaml::Mapping;

use super::sort_place::check_sortable;
use super::{child_rel, finish, load_synced_at, locate, persist, scope, Mutation};
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{pin_into, validate_component, Journal, StorageLock};
use crate::services::tree::depth;
use crate::services::tree::tree_store::{self, get_node_mut};

// Each move is (file, subfolder, new name).
pub fn move_into_folders(root: &Path, folder: &[String], moves: &[(String, String, String)]) -> R<Mutation> {
    const OP: &str = "group by dictionary";
    let _lock = StorageLock::acquire(root)?;
    let (mut data, synced) = load_synced_at(root, folder)?;
    check_sortable(root, &data, folder)?;
    let to = locate(root, &data, folder)?;
    if to.ghost {
        return Err(FmError::GhostNotAllowed { op: OP.to_string() });
    }
    let mut journal = Journal::new();
    let mut made = BTreeSet::new();
    let mut used = BTreeSet::new();
    for (file, sub, name) in moves {
        let attempt = (|| {
            for part in [file, sub, name] {
                validate_component(part)?;
            }
            let dir = to.abs.join(sub);
            if !dir.is_dir() {
                journal.mkdir_in(root, &dir)?;
                made.insert(sub.clone());
            }
            let _pin = pin_into(root, &dir)?;
            let target = dir.join(name);
            if target.exists() {
                return Err(FmError::AlreadyExists { name: format!("{sub}/{name}") });
            }
            journal.rename(&to.abs.join(file), &target)
        })();
        if let Err(e) = attempt {
            return Err(journal.abort(OP, e));
        }
        used.insert(sub.clone());
    }
    let limit = depth::limit(root)?;
    for sub in &made {
        let rel = child_rel(folder, sub);
        if rel.len() > limit {
            continue;
        }
        let mut entry = Mapping::new();
        if let Err(e) = tree_store::sync_subtree(root, &rel, &mut entry) {
            return Err(journal.abort(OP, e));
        }
        match get_node_mut(&mut data, folder) {
            Some(slot) => slot.insert(sub.clone().into(), entry.into()),
            None => return Err(journal.abort(OP, FmError::NotFound { rel_parts: folder.to_vec() })),
        };
    }
    let mut touched = vec![folder.to_vec()];
    touched.extend(used.iter().map(|sub| child_rel(folder, sub)));
    persist(root, &data, journal, OP, &scope(&synced, touched.clone()))?;
    Ok(finish(root, &data, false, Some(folder.to_vec()), Vec::new(), scope(&synced, touched)))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::test_support::{rel, storage, TempDir};

    const REVIEW: &[&str] = &["100.WORK", "98.WORK"];

    fn ready(tag: &str) -> TempDir {
        let dir = storage(tag, &["998.Review", "100.WORK/98.WORK"], "100.WORK:\n  type: NODE-L1\n  98.WORK: {type: REV}\n");
        fs::write(dir.path().join("100.WORK").join("98.WORK").join("notes.md"), "keep").unwrap();
        dir
    }

    fn notes_into(sub: &str) -> Vec<(String, String, String)> {
        vec![("notes.md".to_string(), sub.to_string(), "notes.md".to_string())]
    }

    #[test]
    fn a_file_moves_into_the_subfolder_made_for_it() {
        let dir = ready("fg-move");
        move_into_folders(dir.path(), &rel(REVIEW), &notes_into("Notes")).unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("100.WORK").join("98.WORK").join("Notes").join("notes.md")).unwrap(), "keep");
    }

    #[cfg(windows)]
    #[test]
    fn a_subfolder_that_is_a_junction_is_refused_and_the_file_stays() {
        let dir = ready("fg-junction");
        let outside = TempDir::new("fg-junction-outside");
        let review = dir.path().join("100.WORK").join("98.WORK");
        if !crate::test_support::junction(&review.join("Notes"), outside.path()) {
            eprintln!("skipped: could not create a junction");
            return;
        }
        let err = move_into_folders(dir.path(), &rel(REVIEW), &notes_into("Notes")).unwrap_err();
        assert!(matches!(&err, FmError::InvalidPath { reason, .. } if reason.contains("Notes")), "{err:?}");
        assert_eq!(fs::read_to_string(review.join("notes.md")).unwrap(), "keep");
        assert!(crate::test_support::names(outside.path()).is_empty());
        fs::remove_dir(review.join("Notes")).unwrap();
    }
}
