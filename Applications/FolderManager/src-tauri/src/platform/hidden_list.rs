// The freedesktop `.hidden` file: a folder lists the names of the children its file manager hides, so nothing is ever renamed.
#[cfg(all(unix, not(target_os = "macos")))]
use std::path::Path;

// The new text of the list, or None when it already says what is asked; an empty text means no name is left.
pub(super) fn edit(text: &str, names: &[String], on: bool) -> Option<String> {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let before = lines.len();
    let mut changed = false;
    if on {
        for name in names {
            if !lines.contains(name) {
                lines.push(name.clone());
                changed = true;
            }
        }
    } else {
        lines.retain(|line| !names.contains(line));
        changed = lines.len() != before;
    }
    changed.then(|| if lines.is_empty() { String::new() } else { lines.join("\n") + "\n" })
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn listed(dir: &Path, name: &str) -> bool {
    std::fs::read_to_string(dir.join(crate::domain::config::HIDDEN_LIST_FILE)).is_ok_and(|text| text.lines().any(|line| line == name))
}

// The file appears with the first hidden name and goes with the last one.
#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn update(dir: &Path, names: &[String], on: bool) -> std::io::Result<()> {
    let file = dir.join(crate::domain::config::HIDDEN_LIST_FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    match edit(&text, names, on) {
        None => Ok(()),
        Some(next) if next.is_empty() => std::fs::remove_file(&file),
        Some(next) => crate::infra::fs_safe::write_atomic_io(&file, next.as_bytes()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_name_is_added_once_and_the_other_lines_stay() {
        assert_eq!(edit("", &names(&["02.Bio"]), true).as_deref(), Some("02.Bio\n"));
        assert_eq!(edit("Music\n", &names(&["02.Bio"]), true).as_deref(), Some("Music\n02.Bio\n"));
        assert_eq!(edit("Music\n02.Bio\n", &names(&["02.Bio"]), true), None);
        assert_eq!(edit("Music", &names(&["A", "A"]), true).as_deref(), Some("Music\nA\n"));
    }

    #[test]
    fn a_name_is_removed_and_an_empty_list_is_reported_as_empty() {
        assert_eq!(edit("Music\n02.Bio\n", &names(&["02.Bio"]), false).as_deref(), Some("Music\n"));
        assert_eq!(edit("02.Bio\n", &names(&["02.Bio"]), false).as_deref(), Some(""));
        assert_eq!(edit("Music\n", &names(&["02.Bio"]), false), None);
        assert_eq!(edit("", &names(&["02.Bio"]), false), None);
    }

    #[test]
    fn windows_line_endings_are_read_and_names_match_whole_lines() {
        assert_eq!(edit("02.Bio\r\nMusic\r\n", &names(&["02.Bio"]), false).as_deref(), Some("Music\n"));
        assert_eq!(edit("02.Bio.old\n", &names(&["02.Bio"]), true).as_deref(), Some("02.Bio.old\n02.Bio\n"));
        assert_eq!(edit("02.Bio.old\n", &names(&["02.Bio"]), false), None);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_file_is_created_with_the_first_name_and_removed_with_the_last() {
        let dir = crate::test_support::TempDir::new("hidden-list");
        let file = dir.path().join(".hidden");
        update(dir.path(), &names(&["A", "B"]), true).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "A\nB\n");
        assert!(listed(dir.path(), "A") && !listed(dir.path(), "C"));
        update(dir.path(), &names(&["A"]), false).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "B\n");
        update(dir.path(), &names(&["B"]), false).unwrap();
        assert!(!file.exists());
        update(dir.path(), &names(&["B"]), false).unwrap();
    }
}
