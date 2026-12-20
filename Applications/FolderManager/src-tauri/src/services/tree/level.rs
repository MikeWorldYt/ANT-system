// The rows one folder shows, read without the storage lock by the IPC command and the MCP tools alike.
use std::path::Path;

use serde_yaml::Mapping;

use crate::app::storage_session::Storage;
use crate::domain::config::REVIEW_FOLDER;
use crate::domain::error::R;
use crate::infra::fs_safe::validate_component;
use crate::infra::scan::list_tracked_subdirs;
use crate::infra::storage::db::Store;
use crate::services::tree::review_links;
use crate::services::tree::tree_node::{build_children, fill_children, NodeMoves, TreeNode};

// The review folder lists links to owners anywhere in the tree, so it reads only the categories its shortcuts start with.
fn review_data(store: &Store, root: &Path, rel_parts: &[String]) -> R<Mapping> {
    let mut data = store.read_level(rel_parts)?;
    let leads = review_links::link_leads(root);
    for top in list_tracked_subdirs(root)?.into_iter().filter(|top| top != &rel_parts[0] && top.chars().next().is_some_and(|c| leads.contains(&c))) {
        data.extend(store.read_level(&[top])?);
    }
    Ok(data)
}

// Every other level needs only its own branch.
fn level_data(storage: &Storage, root: &Path, rel_parts: &[String]) -> R<Mapping> {
    rel_parts.iter().try_for_each(|part| validate_component(part))?;
    storage.read_store(root, |store| match rel_parts {
        [top] if top.eq_ignore_ascii_case(REVIEW_FOLDER) => review_data(store, root, rel_parts),
        _ => store.read_level(rel_parts),
    })
}

pub fn level(storage: &Storage, root: &Path, rel_parts: &[String]) -> R<(Mapping, Vec<TreeNode>)> {
    let data = level_data(storage, root, rel_parts)?;
    let kids = build_children(root, &data, rel_parts)?;
    Ok((data, kids))
}

pub fn children(storage: &Storage, root: &Path, rel_parts: &[String]) -> R<Vec<TreeNode>> {
    let (data, mut kids) = level(storage, root, rel_parts)?;
    fill_children(root, &data, &mut kids)?;
    Ok(kids)
}

// The same rows as children, sent in chunks; None when the listing was cancelled.
pub fn stream_children(storage: &Storage, root: &Path, rel_parts: &[String], cancelled: impl Fn() -> bool, send: impl FnMut(Vec<TreeNode>) -> R<()>) -> R<Option<Vec<NodeMoves>>> {
    crate::services::tree::tree_node::stream_children(root, &level_data(storage, root, rel_parts)?, rel_parts, cancelled, send)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{rel, storage};

    #[test]
    fn the_review_folder_lists_its_links_from_only_the_categories_they_start_with() {
        let dir = storage("level-review", &["100.WORK/02.Beta/REV.Beta", "200.HOME/01.Own/REV.Own", "998.Review"], "100.WORK:\n  type: NODE-L1\n  02.Beta:\n    type: NODE-L2\n200.HOME:\n  type: NODE-L1\n  01.Own:\n    type: NODE-L2\n998.Review:\n  type: REV\n");
        std::fs::write(dir.path().join("998.Review/102.00.Beta.lnk"), "").unwrap();
        let session = Storage::resolve(dir.path().to_path_buf());
        let data = level_data(&session, dir.path(), &rel(&["998.Review"])).unwrap();
        assert!(data.contains_key("100.WORK") && data.contains_key("998.Review") && !data.contains_key("200.HOME"));
        let kids = children(&session, dir.path(), &rel(&["998.Review"])).unwrap();
        assert!(kids.iter().any(|k| k.name == "102.00.Beta" && k.linked));
    }
}
