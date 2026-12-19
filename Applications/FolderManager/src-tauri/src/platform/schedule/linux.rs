// Installs a task as a systemd user timer, or as a crontab line where no user systemd answers.
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::unix_io::{checked, fail, home, output, remove as remove_file, write};
use super::{cron, systemd, Job};
use crate::domain::error::R;

fn unit_dir() -> R<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    let config = match config {
        Some(dir) => dir,
        None => home()?.join(".config"),
    };
    Ok(config.join("systemd/user"))
}

// An installed systemctl is not enough: containers and some logins have no user manager to talk to.
fn has_systemd() -> bool {
    output("systemctl", &["--user", "show-environment"]).is_ok_and(|o| o.status.success())
}

fn systemctl(args: &[&str]) -> R<()> {
    checked("systemctl", &[&["--user"][..], args].concat()).map(drop)
}

// The new schedule goes in before the other kind is dropped, so a failure never leaves the storage with none.
pub fn install(job: &Job) -> R<()> {
    if !has_systemd() {
        set_cron(job.id, Some(&cron::line(job)))?;
        return remove_units(job.id, false);
    }
    let dir = unit_dir()?;
    let timer = format!("{}.timer", job.id);
    write(&dir.join(format!("{}.service", job.id)), &systemd::service(job))?;
    write(&dir.join(&timer), &systemd::timer(job))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", &timer])?;
    set_cron(job.id, None)
}

pub fn remove(id: &str) -> R<()> {
    let units = remove_units(id, has_systemd());
    let line = set_cron(id, None);
    units.and(line)
}

fn remove_units(id: &str, live: bool) -> R<()> {
    let dir = unit_dir()?;
    let timer = format!("{id}.timer");
    if !dir.join(&timer).exists() {
        return Ok(());
    }
    if live {
        systemctl(&["disable", "--now", &timer])?;
    } else {
        // Without a user manager nothing else drops the link that enable made.
        remove_file(&dir.join("timers.target.wants").join(&timer))?;
    }
    remove_file(&dir.join(&timer))?;
    remove_file(&dir.join(format!("{id}.service")))?;
    if live {
        systemctl(&["daemon-reload"])?;
    }
    Ok(())
}

// Only a crontab that was read in full, or is known to be absent, is ever written back.
fn set_cron(id: &str, line: Option<&str>) -> R<()> {
    let listed = match Command::new("crontab").arg("-l").env("LC_ALL", "C").output() {
        // Without the command there is no line of ours to remove.
        Err(e) if e.kind() == ErrorKind::NotFound && line.is_none() => return Ok(()),
        Err(e) => return Err(fail(format!("No systemd user session, and crontab could not be started: {e}"))),
        Ok(listed) => listed,
    };
    let existing = if listed.status.success() {
        String::from_utf8(listed.stdout).map_err(|_| fail("The crontab is not valid UTF-8, so it was left unchanged".to_string()))?
    } else {
        let error = String::from_utf8_lossy(&listed.stderr);
        // BusyBox reports a user without a crontab as a missing file.
        if !error.contains("no crontab") && !error.contains("No such file") {
            return Err(fail(format!("Could not read the crontab: {}", error.trim())));
        }
        String::new()
    };
    let updated = cron::merge(&existing, id, line);
    if updated == existing {
        return Ok(());
    }
    save_cron(&updated)
}

fn save_cron(text: &str) -> R<()> {
    let failed = |e: std::io::Error| fail(format!("Could not write the crontab: {e}"));
    let mut child = Command::new("crontab").arg("-").stdin(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(failed)?;
    // Dropping the pipe after the write is what ends crontab's input.
    let sent = child.stdin.take().map_or(Ok(()), |mut pipe| pipe.write_all(text.as_bytes()));
    let out = child.wait_with_output().map_err(failed)?;
    if !out.status.success() {
        return Err(fail(format!("Could not write the crontab: {}", String::from_utf8_lossy(&out.stderr).trim())));
    }
    sent.map_err(failed)
}
