// Dry-run planner that maps legacy workboard folder names to the new shape before any rename runs.
use std::collections::HashMap;
use std::path::Path;

use serde::Serialize;

use crate::domain::error::R;
use crate::domain::names::shape::{compose, is_legacy_workboard, parse_legacy_workboard, split_workboard, validate_editable, NameShape};
use crate::infra::fs_safe::{dir_entries, is_link, same_name};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "reason")]
pub enum ItemStatus {
    Ready,
    Conflict(String),
    Invalid(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyMeta {
    pub date: Option<String>,
    pub breadcrumb: Option<String>,
    pub holder: Option<String>,
    pub kind: Option<String>,
}

impl LegacyMeta {
    // Shaped for Store::set_node_meta so the apply step stores it unchanged.
    pub fn changes(&self) -> Vec<(&'static str, Option<&str>)> {
        vec![("created", self.date.as_deref()), ("breadcrumb", self.breadcrumb.as_deref()), ("owner", self.holder.as_deref()), ("kind", self.kind.as_deref())]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub path: Vec<String>,
    pub old_name: String,
    pub new_name: String,
    pub meta: LegacyMeta,
    pub status: ItemStatus,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub total: usize,
    pub ready: usize,
    pub conflicts: usize,
    pub invalid: usize,
    pub items: Vec<PlanItem>,
}

pub fn plan_legacy_names(root: &Path) -> R<Plan> {
    let mut items = Vec::new();
    walk(root, &mut Vec::new(), &mut items)?;
    let mut plan = Plan { total: items.len(), ..Default::default() };
    for i in &items {
        match i.status { ItemStatus::Ready => plan.ready += 1, ItemStatus::Conflict(_) => plan.conflicts += 1, ItemStatus::Invalid(_) => plan.invalid += 1 }
    }
    plan.items = items;
    Ok(plan)
}

fn walk(dir: &Path, rel: &mut Vec<String>, out: &mut Vec<PlanItem>) -> R<()> {
    let mut kept = Vec::new();
    let mut legacy = Vec::new();
    let mut descend = Vec::new();
    for entry in dir_entries(dir, "read folder")? {
        let entry = entry?;
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_dir() || is_link(&meta) { continue; }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
        if name.starts_with('.') { continue; }
        if is_legacy_workboard(&name) { legacy.push(name); continue; }
        // Workboard contents are the user's work, never other workboards.
        if split_workboard(&name).is_none() { descend.push(name.clone()); }
        kept.push(name);
    }
    let mut planned: Vec<PlanItem> = legacy.into_iter().map(|old| plan_item(rel, old)).collect();
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, item) in planned.iter().enumerate() {
        if item.status == ItemStatus::Ready { by_name.entry(item.new_name.to_lowercase()).or_default().push(idx); }
    }
    for idxs in by_name.values() {
        for &i in idxs {
            let new = planned[i].new_name.clone();
            if let Some(existing) = kept.iter().find(|k| same_name(k, &new)) {
                planned[i].status = ItemStatus::Conflict(format!("A folder named \"{existing}\" already exists"));
            } else if idxs.len() > 1 {
                let others: Vec<&str> = idxs.iter().filter(|&&o| o != i).map(|&o| planned[o].old_name.as_str()).collect();
                planned[i].status = ItemStatus::Conflict(format!("Also resolves to \"{new}\": {}", others.join(", ")));
            }
        }
    }
    out.append(&mut planned);
    for name in descend {
        rel.push(name);
        let r = walk(&dir.join(rel.last().unwrap()), rel, out);
        rel.pop();
        r?;
    }
    Ok(())
}

fn plan_item(rel: &[String], old: String) -> PlanItem {
    let mut path = rel.to_vec();
    path.push(old.clone());
    let l = parse_legacy_workboard(&old).unwrap_or_default();
    let editable = l.name.split_whitespace().collect::<Vec<_>>().join("-");
    let new_name = compose(&NameShape { fixed: l.fixed, editable: editable.clone() });
    let status = match validate_editable(&editable) { Ok(()) => ItemStatus::Ready, Err(e) => ItemStatus::Invalid(e.to_string()) };
    PlanItem { path, old_name: old, new_name, meta: LegacyMeta { date: l.date, breadcrumb: l.breadcrumb, holder: l.holder, kind: l.kind }, status }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{legacy_workboard_storage, TempDir};

    #[test]
    fn plans_fixture_without_touching_disk() {
        let (dir, rels) = legacy_workboard_storage("migrate-names-plan");
        let plan = plan_legacy_names(dir.path()).unwrap();
        assert_eq!(plan.total, rels.len());
        assert_eq!(plan.ready + plan.conflicts + plan.invalid, plan.total);
        let first = plan.items.iter().find(|i| i.old_name.starts_with("PJ.145_")).unwrap();
        assert_eq!(first.new_name, "PJ.145_Some-Project-Name");
        assert_eq!(first.meta.holder.as_deref(), Some("Holder-A"));
        assert!(plan.items.iter().any(|i| i.path.len() == 3 && i.old_name.starts_with("PJ.147_")));
        for r in &rels { assert!(dir.path().join(r.join("/")).is_dir()); }
    }

    #[test]
    fn flags_collisions_never_suffixes() {
        let dir = TempDir::new("migrate-names-clash");
        dir.mkdir("100.WORK/PJ.1_(25-01-01) A [H]_DOC_Same Name");
        dir.mkdir("100.WORK/PJ.1_(25-01-02) B_DOC_Same Name");
        dir.mkdir("100.WORK/PJ.2_(25-01-03) A_DOC_Taken");
        dir.mkdir("100.WORK/PJ.2_Taken");
        let plan = plan_legacy_names(dir.path()).unwrap();
        assert_eq!((plan.total, plan.conflicts), (3, 3));
        assert!(plan.items.iter().all(|i| !i.new_name.contains('(')));
    }
}
