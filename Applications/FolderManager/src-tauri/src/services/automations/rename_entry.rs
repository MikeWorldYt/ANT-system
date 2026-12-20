// Renames a dictionary entry by rewriting its heading alone, so the batch can send a group elsewhere and keep the user's file as written.
use std::fs;
use std::path::Path;

use super::dictionary::{file_of, is_section, node_name, parse, Spec, FILES_HEADING, NO_GROUP};
use super::node_path::{self, NodePath};
use crate::domain::config::is_hidden_dir;
use crate::domain::error::{FmError, R};
use crate::infra::fs_safe::{io_err, validate_component, write_atomic, StorageLock};
use crate::services::mutations;
use crate::services::tree::{depth, tree_store};

fn refuse(name: &str, reason: &str) -> FmError {
    FmError::InvalidName { name: name.to_string(), reason: reason.to_string() }
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

// The text the parser reads, without `%%` notes, and where each kept piece starts in it and in the file.
fn visible(text: &str) -> (String, Vec<(usize, usize)>) {
    let (mut out, mut pieces, mut at) = (String::new(), Vec::new(), 0);
    for (i, piece) in text.split("%%").enumerate() {
        if i % 2 == 0 {
            pieces.push((out.len(), at));
            out.push_str(piece);
        }
        at += piece.len() + 2;
    }
    (out, pieces)
}

// Each entry's name and where it starts, read as `parse` reads them.
fn headings(visible: &str) -> Vec<(usize, &str)> {
    let (mut out, mut titled, mut at) = (Vec::new(), false, 0);
    for raw in visible.split_inclusive('\n') {
        let end = at + raw.trim_end().len();
        at += raw.len();
        let line = raw.trim();
        let Some(heading) = line.strip_prefix('#').filter(|_| !is_section(line)) else { continue };
        let name = heading.trim_start_matches('#').trim();
        if !titled && !heading.starts_with('#') {
            titled = true;
        } else if !name.is_empty() {
            out.push((end - name.len(), name));
        }
    }
    out
}

// `shadow` leaves an empty entry under the old name, so a farther dictionary's entry of that name stays replaced, as it was before the rename.
fn rename_text(text: &str, entry: &str, to: &str, shadow: bool) -> R<String> {
    let (read, pieces) = visible(text);
    let found = headings(&read);
    if !same(entry, to) && found.iter().any(|(_, n)| same(n, to)) {
        return Err(refuse(to, "the dictionary already has an entry with this name"));
    }
    let hits: Vec<usize> = (0..found.len()).filter(|&i| same(found[i].1, entry)).collect();
    let &[index] = hits.as_slice() else {
        return Err(refuse(entry, if hits.is_empty() { "the dictionary has no such entry" } else { "the dictionary has this entry more than once" }));
    };
    let (start, name) = found[index];
    let in_file = |at: usize| pieces.iter().rev().find(|(v, _)| *v <= at).map_or(at, |(v, o)| o + at - v);
    let (from, until) = (in_file(start), in_file(start + name.len() - 1) + 1);
    if until - from != name.len() {
        return Err(refuse(entry, "a %% note sits inside this heading"));
    }
    let mut next = format!("{}{to}{}", &text[..from], &text[until..]);
    let mut wanted = parse(text);
    wanted[index].folder = to.to_string();
    if shadow {
        let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
        if !next.ends_with('\n') {
            next.push_str(end);
        }
        next.push_str(&format!("{end}%% Empty on purpose: it keeps the entry of this name in a dictionary above out of this folder. %%{end}## {name}{end}"));
        wanted.push(Spec { folder: name.to_string(), ..Spec::default() });
    }
    if parse(&next) != wanted {
        return Err(refuse(to, "the dictionary would not read this name back"));
    }
    Ok(next)
}

fn is_path(heading: &str) -> bool {
    heading.starts_with(node_path::ABS_PREFIX) || node_path::is_relative(heading)
}

fn check_name(entry: &str, to: &str) -> R<()> {
    if to.is_empty() || to.chars().any(char::is_control) {
        return Err(refuse(to, "an entry needs a name on one line"));
    }
    if [entry, to].iter().any(|n| same(n, NO_GROUP) || same(n, FILES_HEADING)) || node_name(to).is_some() {
        return Err(refuse(to, "reserved heading"));
    }
    if is_path(to) {
        return Ok(());
    }
    validate_component(to)?;
    if is_hidden_dir(to) {
        return Err(refuse(to, "reserved name"));
    }
    Ok(())
}

// A heading that reaches no folder, or one that takes no files, would leave the group behind without a word.
fn check_reach(root: &Path, base: &[String], batch: &[String], to: &str) -> R<()> {
    if !is_path(to) {
        return Ok(());
    }
    let reached = if node_path::is_relative(to) { node_path::resolve_relative(root, base, to)? } else { node_path::resolve(root, to)? };
    let NodePath { rel, create } = reached.ok_or_else(|| refuse(to, "no folder of the storage is on this path"))?;
    check_target(root, batch, &rel, create, false)
}

// A folder the tree gives no type takes no files, unless it lies past the depth the tree tracks.
pub fn check_target(root: &Path, batch: &[String], rel: &[String], create: bool, fresh: bool) -> R<()> {
    let refuse = |reason: &str| FmError::InvalidPath { rel_parts: rel.to_vec(), reason: reason.to_string() };
    let data = tree_store::load_level(root, if create { &rel[..rel.len().saturating_sub(1)] } else { rel })?;
    let landing = node_path::check(root, &data, rel, create, fresh)?;
    if rel == batch || landing.as_deref() == Some(batch) {
        return Err(refuse("the files are already in this folder"));
    }
    let holder = if create { &rel[..rel.len() - 1] } else { rel };
    let untracked = (tree_store::get_node(&data, holder).is_none() && holder.len() >= depth::limit(root)?) || (create && mutations::holds_untracked(root, &data, holder)?);
    if !untracked && tree_store::get_type(&data, holder).is_empty() {
        return Err(refuse("this folder takes no files from a batch; pick a node or a worknode"));
    }
    Ok(())
}

fn save(path: &Path, old: &str, new: &str) -> R<()> {
    if new == old {
        return Ok(());
    }
    write_atomic(path, new.as_bytes())
}

pub fn rename_in_storage(root: &Path, folder: &[String], entry: &str, to: &str) -> R<()> {
    let to = to.trim();
    check_name(entry, to)?;
    let _lock = StorageLock::acquire(root)?;
    let mut texts = Vec::new();
    for end in 0..=folder.len() {
        let path = file_of(root, &folder[..end]);
        if path.is_file() {
            let text = fs::read_to_string(&path).map_err(|e| io_err("read the dictionary", &path, &e))?;
            texts.push((end, path, parse(&text), text));
        }
    }
    let has = |specs: &[Spec], name: &str| specs.iter().any(|s| same(&s.folder, name));
    let at = texts.iter().rposition(|(_, _, specs, _)| has(specs, entry)).ok_or_else(|| refuse(entry, "no dictionary above this folder has this entry"))?;
    // In any dictionary of the chain a second entry of that name would replace this one or be replaced by it.
    if !same(entry, to) && texts.iter().any(|(_, _, specs, _)| has(specs, to)) {
        return Err(refuse(to, "a dictionary that reaches this folder already has an entry with this name"));
    }
    let (end, path, _, text) = &texts[at];
    check_reach(root, &folder[..*end], folder, to)?;
    let farther = texts[..at].iter().rev().find_map(|(_, _, specs, _)| specs.iter().rev().find(|s| same(&s.folder, entry)));
    let shadow = !same(entry, to) && farther.is_some_and(|s| *s != Spec { folder: s.folder.clone(), ..Spec::default() });
    save(path, text, &rename_text(text, entry, to, shadow)?)
}

pub fn rename_in_downloads(root: &Path, path: &Path, entry: &str, to: &str) -> R<()> {
    let to = to.trim();
    check_name(entry, to)?;
    let text = fs::read_to_string(path).map_err(|e| io_err("read the dictionary", path, &e))?;
    check_reach(root, &[], &[], to)?;
    save(path, &text, &rename_text(&text, entry, to, false)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::automations::dictionary::load;
    use crate::test_support::{rel, work, TempDir};

    const REVIEW: &[&str] = &["100.WORK", "98.Rev"];

    fn dictionary(dir: &TempDir, at: &str, text: &str) {
        dir.mkdir(&format!("{at}/.ant"));
        fs::write(dir.path().join(at).join(".ant/dictionary.md"), text).unwrap();
    }

    fn read(dir: &TempDir, at: &str) -> String {
        fs::read_to_string(dir.path().join(at).join(".ant/dictionary.md")).unwrap()
    }

    #[test]
    fn only_the_heading_changes_and_notes_are_never_headings() {
        let text = "%%\r\n## Fans\r\n%%\r\n# Fans\r\n- term: cut\r\n\r\n##  Fans  %% ñ note %%\r\n- term: Fans\r\n### files\r\n- Fans, b.png\r\n## Ñu\r\n- ext: png";
        assert_eq!(rename_text(text, "fans", "Más fans", false).unwrap(), text.replace("##  Fans  %%", "##  Más fans  %%"));
        assert_eq!(rename_text(text, "Ñu", "ñu", false).unwrap(), text.replace("## Ñu", "## ñu"));
    }

    #[test]
    fn names_the_parser_would_read_differently_are_refused() {
        let text = "# D\n## A\n- term: x\n## B\n- term: y\n## B\n- term: z\n";
        for to in ["b", "B", "x %% y", "x%%"] {
            assert!(rename_text(text, "A", to, false).is_err(), "{to}");
        }
        assert!(rename_text(text, "B", "C", false).is_err() && rename_text(text, "Gone", "C", false).is_err());
        assert!(rename_text("# D\n## A%% n %%b\n", "Ab", "C", false).is_err());
        assert!(rename_text("# D\n##A\n", "A", "#x", false).is_err());
        for to in ["", "a\nb", "Do Not Group", "Files", "a/b", "..", "con", "NODE.A", ".ant"] {
            assert!(check_name("A", to).is_err(), "{to}");
        }
        assert!(check_name("A", "@/100.WORK/01.A").is_ok());
    }

    #[test]
    fn a_farther_entry_of_the_old_name_stays_replaced() {
        let dir = work("rename-entry-shadow");
        dictionary(&dir, "100.WORK", "# D\n## Fans\n- term: sensei art\n## Other\n- term: o\n");
        dictionary(&dir, "100.WORK/98.Rev", "# D\n## Fans\n- term: sensei\n");
        let review = rel(REVIEW);
        assert!(rename_in_storage(dir.path(), &review, "Fans", "other").is_err());
        rename_in_storage(dir.path(), &review, "Fans", "FANS").unwrap();
        assert_eq!(read(&dir, "100.WORK/98.Rev"), "# D\n## FANS\n- term: sensei\n");
        rename_in_storage(dir.path(), &review, "FANS", "Art").unwrap();
        assert!(read(&dir, "100.WORK/98.Rev").starts_with("# D\n## Art\n- term: sensei\n"));
        let entries = load(dir.path(), &review).unwrap();
        let terms = |name: &str| entries.iter().find(|e| e.folder.eq_ignore_ascii_case(name)).unwrap().terms.clone();
        assert_eq!((terms("Art"), terms("Fans")), (vec!["sensei".to_string()], Vec::new()));
        rename_in_storage(dir.path(), &review, "Art", "Art 2").unwrap();
        assert_eq!(read(&dir, "100.WORK/98.Rev").matches("## ").count(), 2);
    }

    #[test]
    fn a_path_heading_must_reach_a_folder_that_takes_the_files() {
        let dir = work("rename-entry-path");
        dictionary(&dir, "100.WORK/98.Rev", "# D\n## Fans\n- term: sensei\n");
        let review = rel(REVIEW);
        for to in ["@/100.WORK/Gone/Deeper", "@/New", "@/100.WORK/98.Rev", "@/999.Settings/*.X"] {
            assert!(rename_in_storage(dir.path(), &review, "Fans", to).is_err(), "{to}");
        }
        rename_in_storage(dir.path(), &review, "Fans", "@/100.WORK/02.B/PJ.*_My Title").unwrap();
        let entry = load(dir.path(), &review).unwrap().remove(0);
        assert_eq!((entry.node, entry.create), (Some(rel(&["100.WORK", "02.B", "PJ.*_My Title"])), true));
        rename_in_storage(dir.path(), &review, "@/100.WORK/02.B/PJ.*_My Title", "@/100.WORK/98.Rev/*.My fans").unwrap();
        let entry = load(dir.path(), &review).unwrap().remove(0);
        let made = node_path::ensure(dir.path(), &entry.node.unwrap(), None, &mut Default::default()).unwrap();
        let again = load(dir.path(), &review).unwrap().remove(0);
        assert_eq!((made.last().unwrap().as_str(), again.node, again.create), ("PJ_My-fans", Some(made.clone()), false));
        let downloads = dir.path().join("downloads.md");
        fs::write(&downloads, "# D\n## Fans\n- term: sensei\n").unwrap();
        rename_in_downloads(dir.path(), &downloads, "Fans", "@/100.WORK/04.Wkb").unwrap();
        assert_eq!(fs::read_to_string(&downloads).unwrap(), "# D\n## @/100.WORK/04.Wkb\n- term: sensei\n");
    }
}
