// What the tools return: a short row per folder for listings, the full row with its owner for one node, a short note per change.
use std::collections::HashMap;

use serde::Serialize;

use crate::domain::config::{WkbStatus, OWNER_KEYS};
use crate::infra::storage::info::field_of;
use crate::services::mutations::Mutation;
use crate::services::tree::tree_node::TreeNode;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Brief {
    pub name: String,
    pub rel_parts: Vec<String>,
    #[serde(rename = "type")]
    pub node_type: Option<String>,
    pub status: Option<WkbStatus>,
    pub flags: Vec<String>,
    pub file: bool,
    pub ghost: bool,
    pub linked: bool,
    pub locked: bool,
    pub reserved: bool,
    pub favorite: bool,
    pub important: bool,
    pub hidden: bool,
    pub has_children: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<Brief>>,
}

impl Brief {
    // `levels` counts this row, so 1 drops the children the tree already loaded.
    pub fn of(node: &TreeNode, levels: usize) -> Self {
        let children = node.children.as_ref().filter(|_| levels > 1).map(|kids| kids.iter().map(|k| Brief::of(k, levels - 1)).collect());
        Self {
            name: node.name.clone(),
            rel_parts: node.rel_parts.clone(),
            node_type: node.node_type.as_ref().map(|t| t.raw.clone()),
            status: node.status,
            flags: node.flags.clone(),
            file: node.file,
            ghost: node.ghost,
            linked: node.linked,
            locked: node.locked,
            reserved: node.reserved,
            favorite: node.favorite,
            important: node.important,
            hidden: node.hidden,
            has_children: node.has_children,
            children,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    #[serde(flatten)]
    pub node: TreeNode,
    pub owner: Option<String>,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub meta: HashMap<String, String>,
}

impl Detail {
    pub fn of(node: TreeNode, meta: HashMap<String, String>) -> Self {
        let owner = node.info.as_ref().and_then(|i| field_of(i, &OWNER_KEYS)).map(str::to_string);
        Self { node, owner, meta }
    }
}

// The UI's level patches stay out: the agent gets which levels to read again, not the rows themselves.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub changed: String,
    pub rel_parts: Option<Vec<String>>,
    pub levels: Vec<Vec<String>>,
    pub full_tree: bool,
    pub warnings: Vec<String>,
}

impl Change {
    pub fn of(changed: String, m: Mutation) -> Self {
        let levels = m.levels.into_iter().map(|l| l.parent).collect();
        Self { changed, rel_parts: m.select, levels, full_tree: m.tree.is_some(), warnings: m.warnings }
    }
}
