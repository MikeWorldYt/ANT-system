// Text of the systemd user service and timer of one scheduled task.
use super::{Every, Job};

fn what<'a>(job: &Job<'a>) -> &'a str {
    job.flag.trim_start_matches('-')
}

// `%` starts a specifier and a backslash or quote ends the quoted word; the `:` prefix already leaves `$` alone.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%"))
}

pub(super) fn service(job: &Job) -> String {
    let (what, exe, flag, root) = (what(job), quoted(job.exe), job.flag, quoted(job.root));
    format!("[Unit]\nDescription=ANT System Manager {what}\n\n[Service]\nType=oneshot\nExecStart=:{exe} {flag} {root}\n")
}

// Weekly and monthly fall on Monday and day 1, as schtasks does without /D.
pub(super) fn timer(job: &Job) -> String {
    let day = match job.every {
        Every::Day => "*-*-*",
        Every::Week => "Mon *-*-*",
        Every::Month => "*-*-01",
    };
    let (what, hour, minute) = (what(job), job.hour, job.minute);
    format!("[Unit]\nDescription=ANT System Manager {what} schedule\n\n[Timer]\nOnCalendar={day} {hour:02}:{minute:02}:00\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn job(schedule: &str) -> Job<'static> {
        Job::new("id", Path::new("/opt/My App/fm"), "--backup", Path::new(r#"/home/ana/50% "New" $HOME\x"#), schedule, "12:00").unwrap()
    }

    #[test]
    fn the_service_keeps_each_path_one_literal_argument() {
        let text = service(&job("DAILY"));
        assert!(text.contains("Type=oneshot\n"), "{text}");
        assert!(text.contains(r#"ExecStart=:"/opt/My App/fm" --backup "/home/ana/50%% \"New\" $HOME\\x""#), "{text}");
    }

    #[test]
    fn the_timer_follows_the_frequency() {
        assert!(timer(&job("DAILY")).contains("OnCalendar=*-*-* 12:00:00\n"));
        assert!(timer(&job("WEEKLY")).contains("OnCalendar=Mon *-*-* 12:00:00\n"));
        assert!(timer(&job("MONTHLY")).contains("OnCalendar=*-*-01 12:00:00\n"));
        assert!(timer(&job("DAILY")).contains("WantedBy=timers.target\n"));
    }
}
