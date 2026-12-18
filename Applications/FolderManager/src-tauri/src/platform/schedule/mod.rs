// The Linux (systemd, else cron) and macOS (launchd) counterparts of the Windows scheduled tasks.
use std::path::Path;

use crate::domain::error::{FmError, R};

#[cfg(any(test, all(unix, not(target_os = "macos"))))]
mod cron;
#[cfg(any(test, target_os = "macos"))]
mod launchd;
#[cfg(all(unix, not(target_os = "macos")))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
mod systemd;
#[cfg(unix)]
mod unix_io;

#[cfg(all(unix, not(target_os = "macos")))]
pub use linux::{install, remove};
#[cfg(target_os = "macos")]
pub use macos::{install, remove};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Every {
    Day,
    Week,
    Month,
}

pub struct Job<'a> {
    id: &'a str,
    exe: &'a str,
    flag: &'a str,
    root: &'a str,
    every: Every,
    hour: u8,
    minute: u8,
}

// A line break in a path would start a new line in a unit file or a crontab.
fn plain(path: &Path) -> R<&str> {
    path.to_str()
        .filter(|text| !text.chars().any(char::is_control))
        .ok_or_else(|| FmError::Internal { message: format!("Cannot schedule {}: the path holds unreadable or control characters", path.display()) })
}

impl<'a> Job<'a> {
    // `schedule` and `start` are spelled as schtasks takes them, so both systems share one task definition.
    pub fn new(id: &'a str, exe: &'a Path, flag: &'a str, root: &'a Path, schedule: &str, start: &str) -> R<Self> {
        let every = match schedule {
            "DAILY" => Every::Day,
            "WEEKLY" => Every::Week,
            "MONTHLY" => Every::Month,
            _ => return Err(FmError::Internal { message: format!("Unknown schedule {schedule}") }),
        };
        let (hour, minute) = start
            .split_once(':')
            .and_then(|(h, m)| Some((h.parse().ok()?, m.parse().ok()?)))
            .ok_or_else(|| FmError::Internal { message: format!("Unknown start time {start}") })?;
        Ok(Job { id, exe: plain(exe)?, flag, root: plain(root)?, every, hour, minute })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job<'a>(root: &'a str, schedule: &str, start: &str) -> R<Job<'a>> {
        Job::new("id", Path::new("/opt/fm"), "--backup", Path::new(root), schedule, start)
    }

    #[test]
    fn the_schtasks_spelling_is_read() {
        let found = job("/data", "WEEKLY", "12:30").unwrap();
        assert_eq!((found.every, found.hour, found.minute), (Every::Week, 12, 30));
        assert_eq!(job("/data", "DAILY", "12:00").unwrap().every, Every::Day);
        assert_eq!(job("/data", "MONTHLY", "12:00").unwrap().every, Every::Month);
    }

    #[test]
    fn what_cannot_be_scheduled_is_refused() {
        assert!(job("/data\n* * * * * other", "DAILY", "12:00").is_err());
        assert!(job("/data", "HOURLY", "12:00").is_err());
        assert!(job("/data", "DAILY", "").is_err());
    }
}
