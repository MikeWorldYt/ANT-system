// Tells whether the db moved on since a load, for a caller that reloads under the file lock, without keeping a copy of the tree to compare.
use std::path::Path;

use serde_yaml::Mapping;

use super::load;
use crate::domain::error::R;
use crate::infra::storage::db::tree_cache;

// A root no Storage serves keeps no tree between loads, so its mark is a copy to compare against.
pub(crate) enum Mark {
    Kept(u64),
    Copy(Mapping),
}

pub(crate) fn load_marked(root: &Path) -> R<(Mapping, Mark)> {
    let (data, kept) = tree_cache::load(root)?;
    let mark = match kept {
        Some(kept) => Mark::Kept(kept),
        None => Mark::Copy(data.clone()),
    };
    Ok((data, mark))
}

// The db's tree when it may differ from the marked one, None while it is the same.
pub(crate) fn reload_changed(root: &Path, mark: &Mark) -> R<Option<Mapping>> {
    if let Mark::Kept(kept) = mark {
        if !tree_cache::changed_since(root, *kept) {
            return Ok(None);
        }
    }
    let fresh = load(root)?;
    Ok(match mark {
        Mark::Copy(base) if fresh == *base => None,
        _ => Some(fresh),
    })
}
