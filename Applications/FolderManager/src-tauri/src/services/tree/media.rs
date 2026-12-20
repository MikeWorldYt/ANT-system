// Screenshots and recordings have one home: a global folder at the root and a support folder in each main category; templates have the root one only.
use std::fs;
use std::path::Path;

use crate::domain::config::{MEDIA_NODES, TEMPLATES_ROOT};
use crate::domain::error::R;
use crate::domain::names::{editable_part, is_main_category, support_kind};
use crate::infra::fs_safe::{io_err, pin_links};
use crate::infra::scan::visible_folders;

fn make(root: &Path, dir: &Path) -> R<()> {
    pin_links(root, dir).and_then(|_pin| fs::create_dir(dir).map_err(|e| io_err("create folder", dir, &e)))
}

// A category that already has its support folder, under any title, keeps it.
pub fn ensure(root: &Path) -> R<()> {
    let top = visible_folders(root)?;
    if !top.iter().any(|name| name.eq_ignore_ascii_case(TEMPLATES_ROOT)) {
        make(root, &root.join(TEMPLATES_ROOT))?;
    }
    for (word, kind, global) in MEDIA_NODES {
        if !top.iter().any(|name| name.eq_ignore_ascii_case(global)) {
            make(root, &root.join(global))?;
        }
        for category in top.iter().filter(|name| is_main_category(name)) {
            let dir = root.join(category);
            if !visible_folders(&dir)?.iter().any(|name| support_kind(name) == Some(*kind)) {
                make(root, &dir.join(format!("{word}{}", editable_part(category))))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn every_category_gets_its_folders_once() {
        let dir = TempDir::new("media-ensure");
        dir.mkdir("200.WORK/REC.Meetings");
        dir.mkdir("Loose");
        ensure(dir.path()).unwrap();
        ensure(dir.path()).unwrap();
        for path in ["ANT.SCREENSHOTS", "ANT.RECORDINGS", "ANT.TEMPLATES", "200.WORK/SS.WORK", "200.WORK/REC.Meetings"] {
            assert!(dir.path().join(path).is_dir(), "{path}");
        }
        assert!(!dir.path().join("200.WORK/REC.WORK").exists());
        assert!(!dir.path().join("Loose/SS.Loose").exists());
    }
}
