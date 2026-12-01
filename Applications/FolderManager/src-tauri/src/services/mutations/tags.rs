// A worknode's tags travel in its info.json as a list of lowercase words, so searches and the chips read one form.
use std::path::Path;

use serde_yaml::Value;

use super::{editable_target, finish, scope, load_synced_at, parent_of, Mutation};
use crate::domain::error::{FmError, R};
use crate::domain::tree_types::type_base;
use crate::infra::fs_safe::StorageLock;
use crate::infra::storage::info::write_info;

const TAGS_KEY: &str = "tags";

// A comma ends a tag, as it does when typing into the chips, so none can hold one.
pub fn normalize_tags(raw: &[String]) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for tag in raw.iter().flat_map(|t| t.split(',')) {
        let tag: String = tag.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_lowercase();
        if !tag.is_empty() && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

pub fn set_tags(root: &Path, rel: &[String], tags: &[String]) -> R<Mutation> {
    let _lock = StorageLock::acquire(root)?;
    let (data, synced) = load_synced_at(root, parent_of(rel))?;
    let target = editable_target(root, &data, rel, "edit")?;
    if type_base(&target.node_type) != "WKB" {
        return Err(FmError::InvalidPath { rel_parts: rel.to_vec(), reason: "only worknodes have tags".to_string() });
    }
    let tags = normalize_tags(tags);
    let value = (!tags.is_empty()).then(|| Value::Sequence(tags.into_iter().map(Value::String).collect()));
    write_info(&target.abs, &[(&[TAGS_KEY][..], TAGS_KEY, value)])?;
    Ok(finish(root, &data, false, Some(rel.to_vec()), Vec::new(), scope(&synced, vec![rel.to_vec()])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::config::EditableType;
    use crate::services::mutations::{set_details, set_node_type};
    use crate::test_support::*;

    fn words(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn tags_are_trimmed_lowercased_deduped_and_split_on_commas() {
        assert_eq!(normalize_tags(&words(&[" Plans ", "California", "PLANS", "", "  ", "a, B,,c"])), ["plans", "california", "a", "b", "c"]);
        assert!(normalize_tags(&words(&["", ",", " \t "])).is_empty());
    }

    #[test]
    fn set_tags_writes_the_list_keeps_the_rest_and_an_empty_list_clears_it() {
        let dir = academic("tags");
        let p = rel(&["100.ACADEMIC", "02.Bio"]);
        assert!(set_tags(dir.path(), &p, &words(&["x"])).is_err(), "not a worknode yet");
        set_node_type(dir.path(), &p, EditableType::Wkb, None).unwrap();
        set_details(dir.path(), &p, None, Some("Ana")).unwrap();
        let m = set_tags(dir.path(), &p, &words(&[" Plans", "California", "plans"])).unwrap();
        assert_eq!(m.select, Some(p.clone()));
        let info = std::fs::read_to_string(dir.path().join("100.ACADEMIC/02.Bio/.ant/info.json")).unwrap();
        assert!(info.contains("\"tags\": [\"plans\", \"california\"]") && info.contains("\"owner\": \"Ana\""), "{info}");
        set_tags(dir.path(), &p, &[]).unwrap();
        let info = std::fs::read_to_string(dir.path().join("100.ACADEMIC/02.Bio/.ant/info.json")).unwrap();
        assert!(!info.contains("tags") && info.contains("\"owner\": \"Ana\""), "{info}");
    }
}
