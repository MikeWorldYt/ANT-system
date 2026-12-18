// Installs a task as a launchd agent of the logged in user.
use std::ffi::OsStr;
use std::path::PathBuf;

use super::unix_io::{checked, home, output, remove as remove_file, write};
use super::{launchd, Job};
use crate::domain::error::R;

fn agent(id: &str) -> R<PathBuf> {
    Ok(home()?.join("Library/LaunchAgents").join(format!("{}.plist", launchd::label(id))))
}

fn domain() -> R<String> {
    let out = checked("/usr/bin/id", &["-u"])?;
    Ok(format!("gui/{}", String::from_utf8_lossy(&out.stdout).trim()))
}

fn loaded(target: &str) -> R<bool> {
    Ok(output("launchctl", &["print", target])?.status.success())
}

pub fn install(job: &Job) -> R<()> {
    let path = agent(job.id)?;
    let text = launchd::plist(job);
    let domain = domain()?;
    let target = format!("{domain}/{}", launchd::label(job.id));
    if loaded(&target)? {
        // Every launch re-applies the task, and reloading an unchanged agent can fail while it is still unloading.
        if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
            return Ok(());
        }
        checked("launchctl", &["bootout", &target])?;
    }
    write(&path, &text)?;
    checked("launchctl", &[OsStr::new("bootstrap"), OsStr::new(&domain), path.as_os_str()]).map(drop)
}

pub fn remove(id: &str) -> R<()> {
    let target = format!("{}/{}", domain()?, launchd::label(id));
    if loaded(&target)? {
        checked("launchctl", &["bootout", &target])?;
    }
    remove_file(&agent(id)?)
}
