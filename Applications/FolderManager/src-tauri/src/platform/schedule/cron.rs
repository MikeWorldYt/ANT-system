// The crontab line of one scheduled task, marked so only that line is ever replaced or removed.
use super::{Every, Job};

// cron turns a bare `%` into a line break even inside quotes, so it is escaped between two quoted parts.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''").replace('%', r"'\%'"))
}

pub(super) fn line(job: &Job) -> String {
    let days = match job.every {
        Every::Day => "* * *",
        Every::Week => "* * 1",
        Every::Month => "1 * *",
    };
    let (minute, hour, exe, flag, root, id) = (job.minute, job.hour, quoted(job.exe), job.flag, quoted(job.root), job.id);
    format!("{minute} {hour} {days} {exe} {flag} {root} # {id}")
}

pub(super) fn merge(existing: &str, id: &str, line: Option<&str>) -> String {
    let marker = format!(" # {id}");
    let mut out: String = existing.split_inclusive('\n').filter(|old| !old.trim_end().ends_with(&marker)).collect();
    if let Some(line) = line {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const OTHERS: &str = "MAILTO=ana\n# mine\n\n0 1 * * * backup.sh\n0 12 * * * 'fm' --backup '/b' # id-2\n";

    fn job(schedule: &str) -> Job<'static> {
        Job::new("id-1", Path::new("/opt/My App/fm"), "--backup", Path::new("/home/ana's 50% files"), schedule, "12:30").unwrap()
    }

    #[test]
    fn the_line_quotes_for_the_shell_and_escapes_percent_for_cron() {
        let expected = r"30 12 * * * '/opt/My App/fm' --backup '/home/ana'\''s 50'\%' files' # id-1";
        assert_eq!(line(&job("DAILY")), expected);
        assert!(line(&job("WEEKLY")).starts_with("30 12 * * 1 "));
        assert!(line(&job("MONTHLY")).starts_with("30 12 1 * * "));
    }

    #[test]
    fn only_the_line_of_this_task_is_replaced_or_removed() {
        let added = merge(OTHERS, "id-1", Some("new # id-1"));
        assert_eq!(added, format!("{OTHERS}new # id-1\n"));
        assert_eq!(merge(&added, "id-1", Some("newer # id-1")), format!("{OTHERS}newer # id-1\n"));
        assert_eq!(merge(&added, "id-1", None), OTHERS);
        assert_eq!(merge(OTHERS, "id-1", None), OTHERS);
    }

    #[test]
    fn a_last_line_without_a_line_break_is_not_joined() {
        assert_eq!(merge("keep", "id-1", Some("new # id-1")), "keep\nnew # id-1\n");
        assert_eq!(merge("", "id-1", None), "");
    }
}
