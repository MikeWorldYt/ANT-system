// Filters a search answers from the disk alone: what a hit is, its size and dates, its exact name and how deep it sits.
use std::cmp::Ordering;
use std::fs::Metadata;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Only {
    Files,
    Folders,
    Nodes,
    Worknodes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmp {
    Lt,
    Le,
    Eq,
    Ge,
    Gt,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Extra {
    pub only: Option<Only>,
    pub size: Vec<(Cmp, u64)>,
    // Each date is a span of seconds since 1970, [start, end), as wide as what was typed: a year, a month or a day.
    pub modified: Vec<(Cmp, (i64, i64))>,
    pub created: Vec<(Cmp, (i64, i64))>,
    pub names: Vec<String>,
    pub depth: Option<usize>,
}

// Extensions each `kind:` stands for.
pub fn kind_exts(kind: &str) -> &'static [&'static str] {
    match kind.to_ascii_lowercase().as_str() {
        "image" => &["jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "svg", "heic", "psd", "ai", "raw"],
        "video" => &["mp4", "mov", "mkv", "avi", "wmv", "webm", "m4v", "flv"],
        "audio" => &["mp3", "wav", "flac", "aac", "ogg", "m4a", "wma"],
        "doc" => &["pdf", "doc", "docx", "odt", "rtf", "txt", "md"],
        "sheet" => &["xls", "xlsx", "ods", "csv"],
        "slides" => &["ppt", "pptx", "odp", "key"],
        "archive" => &["zip", "rar", "7z", "tar", "gz"],
        "code" => &["rs", "ts", "js", "py", "html", "css", "json", "yaml", "yml", "toml", "c", "cpp", "cs", "java"],
        _ => &[],
    }
}

impl Extra {
    // Returns false when the key is not one of these filters.
    pub fn take(&mut self, key: &str, value: &str) -> bool {
        match key.to_ascii_lowercase().as_str() {
            "type" => {
                self.only = Some(match value.to_ascii_lowercase().as_str() {
                    "folder" => Only::Folders,
                    "node" => Only::Nodes,
                    "worknode" => Only::Worknodes,
                    _ => Only::Files,
                })
            }
            "size" => self.size.extend(parse_size(value)),
            "modified" => self.modified.extend(parse_dates(value)),
            "created" => self.created.extend(parse_dates(value)),
            "name" => self.names.push(value.to_string()),
            "depth" => self.depth = value.parse().ok(),
            _ => return false,
        }
        true
    }

    // Folder sizes are not read during a walk, so a size asks for files.
    pub fn files_only(&self) -> bool {
        self.only == Some(Only::Files) || !self.size.is_empty()
    }

    pub fn folders_only(&self) -> bool {
        matches!(self.only, Some(Only::Folders | Only::Nodes | Only::Worknodes))
    }

    // The tree type base a `type:node` or `type:worknode` asks for; plain `type:folder` takes any folder.
    pub fn type_base(&self) -> Option<&'static str> {
        match self.only {
            Some(Only::Nodes) => Some("NODE"),
            Some(Only::Worknodes) => Some("WKB"),
            _ => None,
        }
    }

    pub fn type_ok(&self, raw: Option<&str>) -> bool {
        self.type_base().is_none_or(|base| raw.is_some_and(|t| crate::domain::tree_types::type_base(t).eq_ignore_ascii_case(base)))
    }

    pub fn has_dates(&self) -> bool {
        !self.modified.is_empty() || !self.created.is_empty()
    }

    // Something that narrows a file search on its own, without words.
    pub fn picks_files(&self) -> bool {
        self.files_only() || self.has_dates() || !self.names.is_empty()
    }

    pub fn needs_meta(&self) -> bool {
        !self.size.is_empty() || self.has_dates()
    }

    pub fn name_ok(&self, name: &str) -> bool {
        self.names.is_empty() || self.names.iter().any(|n| n.eq_ignore_ascii_case(name))
    }

    // `levels` counts from the scope folder, or from the storage root without one.
    pub fn depth_ok(&self, levels: usize) -> bool {
        self.depth.is_none_or(|d| levels <= d)
    }

    pub fn meta_ok(&self, meta: &Metadata, is_file: bool) -> bool {
        (self.size.is_empty() || (is_file && self.size.iter().all(|&(cmp, n)| holds(meta.len().cmp(&n), cmp))))
            && dates_ok(&self.modified, meta.modified().ok())
            && dates_ok(&self.created, meta.created().ok())
    }
}

fn holds(order: Ordering, cmp: Cmp) -> bool {
    match cmp {
        Cmp::Lt => order == Ordering::Less,
        Cmp::Le => order != Ordering::Greater,
        Cmp::Eq => order == Ordering::Equal,
        Cmp::Ge => order != Ordering::Less,
        Cmp::Gt => order == Ordering::Greater,
    }
}

fn dates_ok(wanted: &[(Cmp, (i64, i64))], time: Option<SystemTime>) -> bool {
    if wanted.is_empty() {
        return true;
    }
    let Some(secs) = time.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).and_then(|d| i64::try_from(d.as_secs()).ok()) else { return false };
    wanted.iter().all(|&(cmp, (start, end))| match cmp {
        Cmp::Lt => secs < start,
        Cmp::Le => secs < end,
        Cmp::Eq => secs >= start && secs < end,
        Cmp::Ge => secs >= start,
        Cmp::Gt => secs >= end,
    })
}

fn split_cmp(value: &str) -> (Cmp, &str) {
    let value = value.trim();
    for (sign, cmp) in [(">=", Cmp::Ge), ("<=", Cmp::Le), (">", Cmp::Gt), ("<", Cmp::Lt), ("=", Cmp::Eq)] {
        if let Some(rest) = value.strip_prefix(sign) {
            return (cmp, rest.trim());
        }
    }
    (Cmp::Eq, value)
}

// "100mb", ">1.5 GB", "<500kb"; units step by 1024, bytes without one.
pub fn parse_size(value: &str) -> Option<(Cmp, u64)> {
    let (cmp, rest) = split_cmp(value);
    let rest = rest.to_ascii_lowercase();
    let at = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
    let number: f64 = rest[..at].parse().ok()?;
    let scale = match rest[at..].trim() {
        "" | "b" => 1.0,
        "k" | "kb" => 1024.0,
        "m" | "mb" => 1024.0 * 1024.0,
        "g" | "gb" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((cmp, (number * scale) as u64))
}

// "2025-01-10..2025-02-05" spans both days whole; any other value is one comparison.
pub fn parse_dates(value: &str) -> Vec<(Cmp, (i64, i64))> {
    match value.split_once("..") {
        Some((from, to)) => match (parse_date(from), parse_date(to)) {
            (Some((_, from)), Some((_, to))) => vec![(Cmp::Ge, from), (Cmp::Le, to)],
            _ => Vec::new(),
        },
        None => parse_date(value).into_iter().collect(),
    }
}

// "2024", ">=2025-01", "<2025-03-15"; a bare date is the whole year, month or day it names.
pub fn parse_date(value: &str) -> Option<(Cmp, (i64, i64))> {
    let (cmp, rest) = split_cmp(value);
    let nums: Vec<i64> = rest.split('-').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    let span = match nums.as_slice() {
        [y] => (days_from_civil(*y, 1, 1), days_from_civil(y + 1, 1, 1)),
        [y, m] if (1..=12).contains(m) => (days_from_civil(*y, *m, 1), if *m == 12 { days_from_civil(y + 1, 1, 1) } else { days_from_civil(*y, m + 1, 1) }),
        [y, m, d] if (1..=12).contains(m) && (1..=31).contains(d) => (days_from_civil(*y, *m, *d), days_from_civil(*y, *m, *d) + 1),
        _ => return None,
    };
    Some((cmp, (span.0 * 86_400, span.1 * 86_400)))
}

// Days since 1970-01-01 for a calendar date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

// Days since 1970-01-01 to a civil date, by Howard Hinnant's algorithm.
pub fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_their_unit_and_comparison() {
        assert_eq!(parse_size(">100mb"), Some((Cmp::Gt, 100 * 1024 * 1024)));
        assert_eq!(parse_size("<1.5 kb"), Some((Cmp::Lt, 1536)));
        assert_eq!(parse_size("12"), Some((Cmp::Eq, 12)));
        assert_eq!(parse_size("big"), None);
    }

    #[test]
    fn dates_span_what_was_typed() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(parse_date("2024"), Some((Cmp::Eq, (days_from_civil(2024, 1, 1) * 86_400, days_from_civil(2025, 1, 1) * 86_400))));
        assert_eq!(parse_date(">=2025-12").map(|(c, (s, e))| (c, e - s)), Some((Cmp::Ge, 31 * 86_400)));
        assert_eq!(parse_date("<2025-03-15").map(|(c, (s, e))| (c, e - s)), Some((Cmp::Lt, 86_400)));
        assert_eq!(parse_date("2025-13"), None);
    }

    #[test]
    fn a_range_keeps_both_end_days() {
        let [(Cmp::Ge, from), (Cmp::Le, to)] = parse_dates("2025-01-10..2025-01-12")[..] else { panic!("not a range") };
        let at = |secs: i64| UNIX_EPOCH + std::time::Duration::from_secs(secs as u64);
        let range = [(Cmp::Ge, from), (Cmp::Le, to)];
        assert!(dates_ok(&range, Some(at(from.0))) && dates_ok(&range, Some(at(to.1 - 1))));
        assert!(!dates_ok(&range, Some(at(to.1))) && !dates_ok(&range, Some(at(from.0 - 1))));
        assert!(parse_dates("2025-01-10..soon").is_empty());
    }

    #[test]
    fn a_date_comparison_uses_the_right_edge_of_its_span() {
        let day = parse_date("2025-01-10").unwrap().1;
        let at = |secs: i64| UNIX_EPOCH + std::time::Duration::from_secs(secs as u64);
        assert!(dates_ok(&[(Cmp::Eq, day)], Some(at(day.0 + 10))));
        assert!(dates_ok(&[(Cmp::Gt, day)], Some(at(day.1))));
        assert!(!dates_ok(&[(Cmp::Gt, day)], Some(at(day.0 + 10))));
        assert!(dates_ok(&[(Cmp::Lt, day)], Some(at(day.0 - 1))));
    }
}
