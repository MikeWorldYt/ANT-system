// Drawn thumbnails kept on disk in the temp folder, named for the file and its size and date, so a changed file draws anew and a gone one is pruned.
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// Unused entries older than this go even when their file is still there.
const MAX_AGE: Duration = Duration::from_secs(60 * 60 * 24 * 60);

pub fn dir() -> PathBuf {
    std::env::temp_dir().join("ANT").join("thumbs")
}

fn hash(value: impl Hash) -> String {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn stamp(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    Some(hash((meta.len(), modified)))
}

fn source_key(path: &Path) -> String {
    hash(path.to_string_lossy().to_lowercase())
}

fn image_key(name: &str) -> Option<&str> {
    name.strip_suffix(".png")?.split_once('-').map(|(key, _)| key)
}

fn remove(path: &Path, what: &str) -> bool {
    match fs::remove_file(path) {
        Ok(()) => true,
        Err(e) if e.kind() == ErrorKind::NotFound => true,
        Err(e) => {
            crate::log_error!("Could not {what} {}: {e}", path.display());
            false
        }
    }
}

// A note is the source path plus a last line with the stamp of the latest draw; notes from older builds hold only the path.
fn read_note(note: &Path) -> std::io::Result<(String, Option<String>)> {
    let text = fs::read_to_string(note)?;
    Ok(match text.rsplit_once('\n') {
        Some((path, stamp)) if stamp.len() == 16 && stamp.bytes().all(|b| b.is_ascii_hexdigit()) => (path.to_owned(), Some(stamp.to_owned())),
        _ => (text, None),
    })
}

// Scanning the folder is only worth it when the source changed, never for each new thumbnail; this also clears the other pixel sizes of the old stamp.
fn drop_stale(dir: &Path, key: &str, stamp: &str) {
    let current = format!("-{stamp}.png");
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if image_key(&name) == Some(key) && !name.ends_with(&current) {
            remove(&entry.path(), "remove the old thumbnail");
        }
    }
}

// The cache is only a speed-up, so a folder that cannot be written still returns the drawn image.
pub fn cached(dir: &Path, path: &Path, pixels: u32, draw: impl FnOnce() -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    let key = source_key(path);
    let Some(stamp) = stamp(path) else { return draw() };
    let file = dir.join(format!("{key}-{pixels}-{stamp}.png"));
    if let Ok(png) = fs::read(&file) {
        return Some(png);
    }
    let png = draw()?;
    let note = dir.join(format!("{key}.src"));
    let previous = read_note(&note);
    let stored = fs::create_dir_all(dir)
        .and_then(|()| fs::write(&file, &png))
        .and_then(|()| fs::write(&note, format!("{}\n{stamp}", path.to_string_lossy())));
    match stored {
        Ok(()) => {
            let unchanged = previous.as_ref().is_ok_and(|(_, last)| last.as_deref() == Some(stamp.as_str()));
            let fresh = previous.as_ref().is_err_and(|e| e.kind() == ErrorKind::NotFound);
            if !unchanged && !fresh {
                drop_stale(dir, &key, &stamp);
            }
        }
        Err(e) => crate::log_error!("Could not cache the thumbnail of {}: {e}", path.display()),
    }
    Some(png)
}

// Each source note names the file its images belong to; once that file is gone, or the images sat unused too long, they all go. Images without a note go only when old, since a draw writes the image before its note.
pub fn prune(dir: &Path) {
    let now = SystemTime::now();
    let mut notes: Vec<(PathBuf, String)> = Vec::new();
    let mut images: HashMap<String, Vec<(PathBuf, bool)>> = HashMap::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(key) = name.strip_suffix(".src") {
            notes.push((path.clone(), key.to_owned()));
        } else if let Some(key) = image_key(&name) {
            let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| now.duration_since(t).ok()).is_some_and(|age| age > MAX_AGE);
            images.entry(key.to_owned()).or_default().push((path, old));
        }
    }
    for (note, key) in notes {
        let gone = match read_note(&note) {
            Ok((path, _)) if path.is_empty() => continue, // a draw is rewriting the note
            Ok((path, _)) => !Path::new(&path).is_file(),
            Err(_) => true,
        };
        let mut left = 0;
        for (image, old) in images.remove(&key).unwrap_or_default() {
            if !(gone || old) || !remove(&image, "prune the thumbnail") {
                left += 1;
            }
        }
        if gone || left == 0 {
            remove(&note, "prune");
        }
    }
    for (image, _) in images.into_values().flatten().filter(|(_, old)| *old) {
        remove(&image, "prune the thumbnail");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn a_change_draws_anew_and_a_gone_file_is_pruned() {
        let dir = TempDir::new("thumbs");
        let cache = dir.path().join("cache");
        let doc = dir.path().join("a.pdf");
        fs::write(&doc, "one").unwrap();
        assert_eq!(cached(&cache, &doc, 128, || Some(vec![1])), Some(vec![1]));
        assert_eq!(cached(&cache, &doc, 128, || Some(vec![9])), Some(vec![1]), "the second read comes from disk");
        fs::write(&doc, "changed").unwrap();
        assert_eq!(cached(&cache, &doc, 128, || Some(vec![2])), Some(vec![2]));
        let pngs = || fs::read_dir(&cache).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "png")).count();
        assert_eq!(pngs(), 1, "the stale image was dropped");
        fs::remove_file(&doc).unwrap();
        prune(&cache);
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 0);
    }

    fn names(cache: &Path, ext: &str) -> Vec<String> {
        let mut found: Vec<String> = fs::read_dir(cache).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(ext)).collect();
        found.sort();
        found
    }

    fn age(path: &Path) {
        let old = SystemTime::now() - MAX_AGE - Duration::from_secs(3600);
        fs::File::options().write(true).open(path).unwrap().set_modified(old).unwrap();
    }

    #[test]
    fn many_sources_prune_only_the_gone_ones() {
        let dir = TempDir::new("thumbs-many");
        let cache = dir.path().join("cache");
        let docs: Vec<PathBuf> = (0..300).map(|i| dir.path().join(format!("d{i}.pdf"))).collect();
        for doc in &docs {
            fs::write(doc, doc.to_string_lossy().as_bytes()).unwrap();
            cached(&cache, doc, 128, || Some(vec![1])).unwrap();
        }
        for doc in docs.iter().step_by(2) {
            fs::remove_file(doc).unwrap();
        }
        prune(&cache);
        assert_eq!(names(&cache, ".png").len(), 150);
        assert_eq!(names(&cache, ".src").len(), 150);
        for doc in docs.iter().skip(1).step_by(2) {
            assert_eq!(cached(&cache, doc, 128, || Some(vec![9])), Some(vec![1]), "a live source keeps its image");
        }
    }

    #[test]
    fn an_orphan_image_goes_only_when_old() {
        let dir = TempDir::new("thumbs-orphan");
        let cache = dir.path();
        let (fresh, old) = (cache.join("aaaaaaaaaaaaaaaa-128-1.png"), cache.join("bbbbbbbbbbbbbbbb-128-1.png"));
        fs::write(&fresh, [1]).unwrap();
        fs::write(&old, [1]).unwrap();
        age(&old);
        prune(cache);
        assert_eq!(names(cache, ".png"), vec!["aaaaaaaaaaaaaaaa-128-1.png".to_owned()]);
    }

    #[test]
    fn an_aged_image_goes_and_takes_its_note_when_none_is_left() {
        let dir = TempDir::new("thumbs-aged");
        let cache = dir.path().join("cache");
        let doc = dir.path().join("a.pdf");
        fs::write(&doc, "one").unwrap();
        cached(&cache, &doc, 128, || Some(vec![1])).unwrap();
        cached(&cache, &doc, 256, || Some(vec![2])).unwrap();
        let small = names(&cache, "").into_iter().find(|n| n.contains("-128-")).unwrap();
        age(&cache.join(small));
        prune(&cache);
        assert_eq!((names(&cache, ".png").len(), names(&cache, ".src").len()), (1, 1));
        for png in names(&cache, ".png") {
            age(&cache.join(png));
        }
        prune(&cache);
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 0);
    }

    #[test]
    fn a_note_from_an_older_build_still_works() {
        let dir = TempDir::new("thumbs-legacy");
        let cache = dir.path().join("cache");
        let doc = dir.path().join("a.pdf");
        fs::write(&doc, "one").unwrap();
        let (key, old_stamp) = (source_key(&doc), stamp(&doc).unwrap());
        fs::create_dir_all(&cache).unwrap();
        fs::write(cache.join(format!("{key}-128-{old_stamp}.png")), [1]).unwrap();
        fs::write(cache.join(format!("{key}.src")), doc.to_string_lossy().as_bytes()).unwrap();
        prune(&cache);
        assert_eq!((names(&cache, ".png").len(), names(&cache, ".src").len()), (1, 1), "a live source with a path-only note is kept");
        assert_eq!(cached(&cache, &doc, 128, || Some(vec![9])), Some(vec![1]));
        fs::write(&doc, "changed").unwrap();
        assert_eq!(cached(&cache, &doc, 128, || Some(vec![2])), Some(vec![2]));
        assert_eq!(names(&cache, ".png").len(), 1, "the stale image of the old note was dropped");
        assert!(fs::read_to_string(cache.join(format!("{key}.src"))).unwrap().starts_with(&*doc.to_string_lossy()));
        fs::remove_file(&doc).unwrap();
        prune(&cache);
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 0);
    }

    #[test]
    fn a_new_pixel_size_keeps_the_other_and_a_change_clears_both() {
        let dir = TempDir::new("thumbs-sizes");
        let cache = dir.path().join("cache");
        let doc = dir.path().join("a.pdf");
        fs::write(&doc, "one").unwrap();
        cached(&cache, &doc, 128, || Some(vec![1])).unwrap();
        cached(&cache, &doc, 256, || Some(vec![2])).unwrap();
        assert_eq!(names(&cache, ".png").len(), 2);
        fs::write(&doc, "changed").unwrap();
        std::thread::scope(|s| {
            s.spawn(|| cached(&cache, &doc, 128, || Some(vec![3])));
            s.spawn(|| cached(&cache, &doc, 256, || Some(vec![4])));
        });
        let current = stamp(&doc).unwrap();
        let pngs = names(&cache, ".png");
        assert_eq!(pngs.len(), 2);
        assert!(pngs.iter().all(|n| n.ends_with(&format!("-{current}.png"))));
    }
}
