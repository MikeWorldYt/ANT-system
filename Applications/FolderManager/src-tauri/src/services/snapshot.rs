// The snapshot the UI loads: the stored tree synced with disk, ids assigned and the search index rebuilt.
use std::path::Path;

use serde_yaml::Mapping;

use crate::domain::model::Copies;
use crate::domain::error::R;
use crate::infra::fs_safe::StorageLock;
use crate::infra::scan::{forget_listings, ListingScope};
use crate::infra::storage::db::Store;
use crate::services::index::footprint;
use crate::services::index::search_index;
use crate::services::tree::tree_node::{build_tree, fill_children, TreeSnapshot};
use crate::services::tree::tree_store;

pub fn snapshot(root: &Path, mode: Copies) -> R<TreeSnapshot> {
    snapshot_data(root, mode, true).map(|(tree, _)| tree)
}

// `index` is off for automatic refreshes, which leave the full search rebuild to the manual one unless the index is empty.
pub(crate) fn snapshot_data(root: &Path, mode: Copies, index: bool) -> R<(TreeSnapshot, Mapping)> {
    let (tree, data) = synced_tree(root, mode)?;
    if index || Store::open_or_create(root)?.fields_empty()? {
        search_index::rebuild_from_nodes(root, &tree.nodes)?;
    }
    Ok((tree, data))
}

// The first load hands the search index to Storage::defer_index, so the window paints before it is written.
pub(crate) fn snapshot_unindexed(root: &Path, mode: Copies) -> R<TreeSnapshot> {
    synced_tree(root, mode).map(|(tree, _)| tree)
}

fn synced_tree(root: &Path, mode: Copies) -> R<(TreeSnapshot, Mapping)> {
    // The sync, footprint and build passes share one listing per folder instead of each reading it.
    let _listings = ListingScope::open();
    let base = tree_store::load(root)?;
    let mut data = base.clone();
    let mut changed = settle(root, &mut data)?;
    let mut copies = Vec::new();
    let mut warnings = Vec::new();
    if changed || !footprint::scan(root, &data)?.is_clean() {
        // Reloading under the file lock keeps this save from overwriting another process's edit.
        let _lock = StorageLock::acquire(root)?;
        let fresh = tree_store::load(root)?;
        // An untouched db means the unlocked pass already holds the synced tree, so the disk walk is not repeated.
        if fresh != base {
            // Another process changed the storage meanwhile, so the folders are listed afresh too.
            forget_listings();
            data = fresh;
            changed |= settle(root, &mut data)?;
        }
        let plan = footprint::plan(root, &mut data, mode)?;
        // Moved entries carry their old subtree, so the new place is synced again.
        if plan.changed {
            settle(root, &mut data)?;
            changed = true;
        }
        copies = plan.copies;
        warnings = plan.warnings;
        if changed {
            tree_store::save(root, &data)?;
        }
    }
    let mut tree = build_tree(root, &data, changed)?;
    tree.copies = copies;
    tree.warnings = warnings;
    fill_children(root, &data, &mut tree.nodes)?;
    Ok((tree, data))
}

// Both always run, as the portfolio pass must see every folder the sync just added.
fn settle(root: &Path, data: &mut Mapping) -> R<bool> {
    let synced = tree_store::sync(root, data)?;
    let reconciled = tree_store::reconcile_portfolios_all(root, data)?;
    // A portfolio made or removed on disk changes its level's listing.
    if reconciled {
        forget_listings();
    }
    Ok(reconciled | synced)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{rel, TempDir};
    use crate::services::tree::depth;
    use crate::services::tree::tree_node::TreeNode;
    use crate::services::tree::tree_store::get_node;

    #[test]
    fn a_raised_depth_limit_loads_and_opens_the_next_level() {
        let dir = TempDir::new("raised-depth");
        dir.mkdir("01.A/01.B/01.C/01.D/01.E");
        crate::infra::storage::db::Store::open_or_create(dir.path()).unwrap().set_setting(depth::DEPTH_KEY, "4").unwrap();
        let tree = snapshot(dir.path(), Copies::Tail).unwrap();
        let child = |n: &TreeNode| n.children.as_ref().map(|k| k[0].clone()).unwrap();
        let l3 = child(&child(&tree.nodes[0]));
        assert!(l3.has_children && l3.actions.change_type && l3.actions.add_next);
        let l4 = child(&l3);
        assert_eq!((l4.name.as_str(), l4.depth), ("01.D", 3));
        assert!(l4.has_children && l4.actions.change_type && l4.actions.add_next);
        let data = tree_store::load(dir.path()).unwrap();
        assert_eq!(tree_store::get_type(&data, &rel(&["01.A", "01.B", "01.C", "01.D"])), "NODE-L4");
        assert!(get_node(&data, &rel(&["01.A", "01.B", "01.C", "01.D", "01.E"])).is_none());
    }

    #[test]
    fn the_shared_listings_build_the_same_tree_as_fresh_reads() {
        let dir = TempDir::new("shared-listings");
        for d in ["01.A/01.B/.git", "01.A/02.C/01.D", "01.A/03.E", "01.A/98.Rev/01.F", "02.G/.github"] {
            dir.mkdir(d);
        }
        for file in ["01.A/03.E/.gitignore", "01.A/02.C/01.D/.gitignore"] {
            std::fs::write(dir.path().join(file), "x").unwrap();
        }
        let shared = snapshot_unindexed(dir.path(), Copies::Tail).unwrap();
        let data = tree_store::load(dir.path()).unwrap();
        let mut fresh = build_tree(dir.path(), &data, shared.yaml_changed).unwrap();
        fill_children(dir.path(), &data, &mut fresh.nodes).unwrap();
        assert_eq!(shared.nodes, fresh.nodes);
        let node = |parts: &[&str]| {
            let mut at = &shared.nodes;
            let mut found = None;
            for part in parts {
                let n = at.iter().find(|n| n.name == *part).unwrap();
                found = Some(n);
                at = n.children.as_ref().unwrap_or(at);
            }
            found.map(|n| (n.has_folders, n.is_git)).unwrap()
        };
        assert_eq!(node(&["01.A"]), (true, false));
        assert_eq!(node(&["01.A", "01.B"]), (true, true));
        assert_eq!(node(&["01.A", "02.C"]), (true, false));
        assert_eq!(node(&["01.A", "02.C", "01.D"]), (false, true));
        assert_eq!(node(&["01.A", "03.E"]), (false, true));
        assert_eq!(node(&["01.A", "98.Rev"]), (true, false));
        assert_eq!(node(&["02.G"]), (true, true));
    }

    #[test]
    fn a_search_before_the_deferred_index_is_written_waits_for_it() {
        let dir = crate::test_support::work("deferred-index");
        let storage = crate::app::storage_session::Storage::resolve(dir.path().to_path_buf());
        let tree = snapshot_unindexed(dir.path(), Copies::Tail).unwrap();
        assert!(Store::open_or_create(dir.path()).unwrap().fields_empty().unwrap());
        storage.defer_index(dir.path(), tree.nodes);
        let found = storage.with_reader(|store| store.search(&crate::domain::search::parse_query("keep"))).unwrap();
        assert_eq!(found, [rel(&["100.WORK", "01.A", "01.Keep"])]);
    }
}
