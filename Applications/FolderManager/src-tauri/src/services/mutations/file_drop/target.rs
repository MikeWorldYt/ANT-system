// Decides which folder receives files dropped on a tree node, following the intake rules for loose files.
use serde_yaml::Mapping;

use crate::domain::tree_types::{flags_in, type_base};
use crate::domain::config::DATA_FLAG;
use crate::domain::error::{FmError, R};
use crate::services::intake::{node_type, review_child};
use crate::services::mutations::child_rel;
use crate::services::tree::review_links::is_link_path;
use crate::services::tree::tree_node::is_reserved;
use crate::services::tree::tree_store::{get_node, is_locked_type};

// A plain node that keeps no files and has no review folder yet, which a drop on it makes first.
pub(crate) fn lacks_review(rel: &[String], node: &Mapping) -> bool {
    type_base(node_type(node)) == "NODE" && !flags_in(node).iter().any(|f| f == DATA_FLAG) && review_child(rel, node).is_none()
}

// Folders inside a review, resource or recording folder hold loose material, so they take drops with no rules of their own.
pub(crate) fn inside_support(data: &Mapping, rel: &[String]) -> bool {
    (1..rel.len()).any(|n| get_node(data, &rel[..n]).is_some_and(|a| matches!(type_base(node_type(a)), "REV" | "SS" | "REC" | "RES")))
}

// The folder a drop on `rel` would end in, or its refusal; None when only the drop itself can tell, after it syncs the tree.
pub(crate) fn landing(data: &Mapping, rel: &[String]) -> R<Option<Vec<String>>> {
    match get_node(data, rel) {
        Some(_) if !is_link_path(rel) && inside_support(data, rel) => Ok(Some(rel.to_vec())),
        Some(node) if !is_link_path(rel) && !node_type(node).is_empty() && !lacks_review(rel, node) => destination(rel, node).map(Some),
        _ => Ok(None),
    }
}

pub(crate) fn destination(rel: &[String], node: &Mapping) -> R<Vec<String>> {
    let refuse = |reason: &str| FmError::InvalidPath { rel_parts: rel.to_vec(), reason: reason.to_string() };
    let Some(top) = rel.first() else {
        return Err(refuse("files cannot be dropped on the storage root"));
    };
    // Everything under a reserved root belongs to the app, not only the root folder itself.
    if is_reserved(std::slice::from_ref(top)) {
        return Err(FmError::Reserved { rel_parts: rel.to_vec() });
    }
    let raw = node_type(node);
    // Resource and template folders stay locked as folders but take reusable assets from the node below.
    if matches!(type_base(raw), "REV" | "SS" | "REC" | "RES" | "TPL") {
        return Ok(rel.to_vec());
    }
    if is_locked_type(raw) {
        return Err(FmError::Locked { rel_parts: rel.to_vec(), node_type: raw.to_string() });
    }
    match type_base(raw) {
        "WKB" | "OUT" => Ok(rel.to_vec()),
        "NODE" if flags_in(node).iter().any(|f| f == DATA_FLAG) => Ok(rel.to_vec()),
        "NODE" => review_child(rel, node)
            .map(|review| child_rel(rel, review))
            .ok_or_else(|| refuse("the folder has no review folder to receive the files")),
        "" => Err(refuse("the folder has no type in the tree yet; refresh and retry")),
        other => Err(refuse(&format!("{other} folders do not take dropped files"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::rel;

    fn node(yaml: &str) -> Mapping {
        serde_yaml::from_str(yaml).unwrap()
    }

    fn dest(parts: &[&str], yaml: &str) -> R<Vec<String>> {
        destination(&rel(parts), &node(yaml))
    }

    const WITH_REVIEW: &str = "type: NODE-L2\n98.Toki: {type: REV-L2}\n01.Sub: {type: NODE-L3}\n";

    #[test]
    fn a_data_node_and_a_worknode_take_the_files_themselves() {
        let data = dest(&["100.A", "04.Data"], "type: NODE-L2\nflags: data\n98.Data: {type: REV-L2}\n").unwrap();
        assert_eq!(data, rel(&["100.A", "04.Data"]));
        assert_eq!(dest(&["100.A", "PJ.001_Web"], "type: WKB-L2\n").unwrap(), rel(&["100.A", "PJ.001_Web"]));
    }

    #[test]
    fn a_node_without_data_sends_the_files_to_its_review_child() {
        assert_eq!(dest(&["100.A", "03.Toki"], WITH_REVIEW).unwrap(), rel(&["100.A", "03.Toki", "98.Toki"]));
        let main = "type: NODE-L1\nflags: main\n98.A: {type: REV-L1}\n";
        assert_eq!(dest(&["100.A"], main).unwrap(), rel(&["100.A", "98.A"]));
        let other_flag = "type: NODE-L2\nflags: user\n98.B: {type: REV-L2}\n";
        assert_eq!(dest(&["100.A", "02.B"], other_flag).unwrap(), rel(&["100.A", "02.B", "98.B"]));
    }

    #[test]
    fn an_extra_review_does_not_take_the_files_of_the_node() {
        let yaml = "type: NODE-L2\n98.Old: {type: REV-L3}\nREV.Math: {type: REV-L3}\n";
        assert_eq!(dest(&["100.A", "01.Math"], yaml).unwrap(), rel(&["100.A", "01.Math", "REV.Math"]));
    }

    #[test]
    fn a_node_without_a_review_child_is_refused() {
        let err = dest(&["100.A", "05.Bare"], "type: NODE-L2\n98.Fake: {type: NODE-L3}\n").unwrap_err();
        assert!(matches!(&err, FmError::InvalidPath { reason, .. } if reason.contains("no review folder")), "{err:?}");
    }

    #[test]
    fn support_folders_take_the_files_but_config_stays_locked() {
        for t in ["RES", "TPL", "SS-L3", "REC-L3"] {
            assert_eq!(dest(&["100.A", "01.Math", "98.A"], &format!("type: {t}\n")).unwrap(), rel(&["100.A", "01.Math", "98.A"]), "{t}");
        }
        let err = dest(&["100.A", "98.A"], "type: CFG\n").unwrap_err();
        assert!(matches!(&err, FmError::Locked { node_type, .. } if node_type == "CFG"), "{err:?}");
    }

    #[test]
    fn a_review_folder_takes_the_files_itself_unless_it_is_reserved() {
        assert_eq!(dest(&["100.A", "03.Toki", "98.Toki"], "type: REV-L3
").unwrap(), rel(&["100.A", "03.Toki", "98.Toki"]));
        for parts in [&["998.Review", "98.Old"][..], &["999.Settings", "98.Cfg"]] {
            let err = dest(parts, "type: REV-L2
").unwrap_err();
            assert!(matches!(err, FmError::Reserved { .. }), "{parts:?}: {err:?}");
        }
    }

    #[test]
    fn reserved_folders_and_their_contents_are_refused() {
        for parts in [&["999.Settings"][..], &["998.review"], &["999.Settings", "00.Core"]] {
            let err = dest(parts, "type: NODE-L1\nflags: data\n").unwrap_err();
            assert!(matches!(err, FmError::Reserved { .. }), "{parts:?}: {err:?}");
        }
    }

    #[test]
    fn the_root_and_untyped_folders_are_refused() {
        assert!(matches!(dest(&[], "type: NODE-L1\n"), Err(FmError::InvalidPath { .. })));
        assert!(matches!(dest(&["100.A", "X"], "{}"), Err(FmError::InvalidPath { .. })));
    }

    #[test]
    fn a_folder_inside_a_support_folder_takes_the_files_itself() {
        let data = node("98.Rev: {type: REV-L2, New folder: {type: NODE-L3}}\n");
        assert!(inside_support(&data, &rel(&["98.Rev", "New folder"])));
        assert!(!inside_support(&data, &rel(&["98.Rev"])));
        assert_eq!(landing(&data, &rel(&["98.Rev", "New folder"])).unwrap(), Some(rel(&["98.Rev", "New folder"])));
    }
}
