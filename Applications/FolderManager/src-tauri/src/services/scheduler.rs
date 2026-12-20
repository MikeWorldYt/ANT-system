// OS scheduled tasks that rerun the app headless (`--backup`, `--sync`, `--watch`) while it is closed.
use std::path::Path;

use crate::domain::error::{FmError, R};
use crate::infra::storage::db::hash;
#[cfg(not(windows))]
use crate::platform::schedule::{self as os_schedule, Job};
#[cfg(windows)]
use crate::platform::windows::powershell::run_powershell;
#[cfg(windows)]
use crate::platform::windows::schtasks::{current_user, schtasks};

// Runs as UTF-8 because schtasks prints the code page of the console, which garbles a storage name with accents.
#[cfg(windows)]
const READ_ARGUMENTS: &str = r"[Console]::OutputEncoding = [Text.Encoding]::UTF8; (Get-ScheduledTask -TaskName $env:FM_TASK -TaskPath '\' -ErrorAction Stop).Actions[0].Arguments";

pub struct Task {
    pub name: &'static str,
    pub flag: &'static str,
    pub start: &'static str,
    pub what: &'static str,
}

fn path_key(text: &str) -> String {
    text.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

// One task per storage, so turning it on in a second storage leaves the first one's alone; a canonical path is no key because a renamed folder has none.
pub fn task_name(task: &Task, root: &Path) -> String {
    format!("{} {}", task.name, hash(&path_key(&root.display().to_string())))
}

fn delete_args(name: &str) -> Vec<String> {
    ["/Delete", "/F", "/TN", name].map(String::from).to_vec()
}

// Backslashes before a closing quote escape it in a command line, so a drive root like D:\ would reach the app as D:".
fn quoted(root: &Path) -> String {
    let text = root.display().to_string();
    let trailing = text.len() - text.trim_end_matches('\\').len();
    format!("\"{text}{}\"", "\\".repeat(trailing))
}

pub fn args(task: &Task, schedule: Option<&str>, exe: &Path, root: &Path) -> Vec<String> {
    let name = task_name(task, root);
    let Some(schedule) = schedule else {
        return delete_args(&name);
    };
    let run = format!("\"{}\" {} {}", exe.display(), task.flag, quoted(root));
    ["/Create", "/F", "/SC", schedule, "/TN", &name, "/TR", &run, "/ST", task.start].map(String::from).to_vec()
}

fn runs_on(task: &Task, arguments: &str, root: &Path) -> bool {
    path_key(arguments) == path_key(&format!("{} {}", task.flag, quoted(root)))
}

// The new task goes in first, so a failure never leaves the storage with none; a fixed-name task of another storage stays until that storage moves it.
#[cfg(any(windows, test))]
fn take_over(
    task: &Task,
    root: &Path,
    read: impl FnOnce() -> R<Option<String>>,
    create: impl FnOnce() -> R<()>,
    delete: impl FnOnce(&[String]) -> R<()>,
) -> R<()> {
    match read()? {
        Some(arguments) if runs_on(task, &arguments, root) => {
            create()?;
            delete(&delete_args(task.name))
        }
        _ => Ok(()),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

// schtasks /Create cannot lift the default 72 h execution limit, so a logon task needs its XML.
pub fn logon_xml(task: &Task, user: &str, exe: &Path, root: &Path) -> String {
    let user = escape(user);
    let command = escape(&exe.display().to_string());
    let arguments = escape(&format!("{} {}", task.flag, quoted(root)));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Hidden>true</Hidden>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{command}</Command>
      <Arguments>{arguments}</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    )
}

// Task Scheduler's own SCHED_S_* codes (ready, running, not run yet...), a run it refused to start and a watch ended by logoff are no failure of the run.
fn problem(task: &Task, code: i64) -> Option<String> {
    if code == 0 || (0x41300..=0x4130F).contains(&code) || code == 0xC000_013A || code == 0x4001_0004 || code == 0x8007_10E0 {
        return None;
    }
    Some(format!("The scheduled {} failed on its last run (result {code:#x}); turn it off and on again in Settings", task.what))
}

fn problems_in(tasks: &[&Task], root: &Path, output: &str) -> Vec<String> {
    let codes: Vec<(&str, i64)> = output.lines().filter_map(|l| l.trim().rsplit_once('=')).filter_map(|(n, c)| Some((n, c.trim().parse().ok()?))).collect();
    tasks.iter().filter_map(|t| codes.iter().find(|(n, _)| *n == task_name(t, root)).and_then(|(_, c)| problem(t, *c))).collect()
}

#[cfg(windows)]
const READ_RESULTS: &str = r"[Console]::OutputEncoding = [Text.Encoding]::UTF8; foreach ($n in $env:FM_TASKS -split '\|') { $t = Get-ScheduledTask -TaskName $n -TaskPath '\' -ErrorAction SilentlyContinue; if ($t) { $n + '=' + ($t | Get-ScheduledTaskInfo).LastTaskResult } }";

// A task that fails runs hidden with no window, so its last result is the only trace the user can be shown.
#[cfg(windows)]
pub fn problems(tasks: &[&Task], root: &Path) -> R<Vec<String>> {
    let names = tasks.iter().map(|t| task_name(t, root)).collect::<Vec<_>>().join("|");
    let env = [("FM_TASKS", std::ffi::OsStr::new(&names))];
    let output = run_powershell(READ_RESULTS, &env, None, std::time::Duration::from_secs(60)).map_err(|message| FmError::Internal { message })?;
    Ok(problems_in(tasks, root, &output))
}

#[cfg(not(windows))]
pub fn problems(_tasks: &[&Task], _root: &Path) -> R<Vec<String>> {
    Ok(Vec::new())
}

// Asking schtasks first keeps PowerShell for the one run that finds the fixed name.
#[cfg(windows)]
fn fixed_name_arguments(task: &Task) -> R<Option<String>> {
    if !schtasks(&["/Query".into(), "/TN".into(), task.name.into()])?.status.success() {
        return Ok(None);
    }
    let env = [("FM_TASK", std::ffi::OsStr::new(task.name))];
    run_powershell(READ_ARGUMENTS, &env, None, std::time::Duration::from_secs(60)).map(Some).map_err(|message| FmError::Internal { message })
}

#[cfg(windows)]
fn delete_fixed_name(task: &Task, args: &[String]) -> R<()> {
    task_result(task, &schtasks(args)?)
}

#[cfg(windows)]
fn drop_fixed_name(task: &Task, root: &Path) -> R<()> {
    take_over(task, root, || fixed_name_arguments(task), || Ok(()), |args| delete_fixed_name(task, args))
}

#[cfg(windows)]
fn write_logon(task: &Task, root: &Path) -> R<()> {
    if dev_build(task) {
        return Ok(());
    }
    let exe = app_exe()?;
    let user = current_user()?;
    // Task Scheduler reads a UTF-16 file with a byte order mark.
    let bytes: Vec<u8> = std::iter::once(0xFEFF_u16).chain(logon_xml(task, &user, &exe, root).encode_utf16()).flat_map(u16::to_le_bytes).collect();
    let file = std::env::temp_dir().join(format!("ant-watch-task-{}.xml", std::process::id()));
    std::fs::write(&file, bytes).map_err(|e| FmError::Internal { message: format!("Could not write the task file: {e}") })?;
    let args = ["/Create".to_string(), "/F".into(), "/TN".into(), task_name(task, root), "/XML".into(), file.display().to_string()];
    let out = schtasks(&args);
    if let Err(e) = std::fs::remove_file(&file) {
        crate::log_error!("Could not remove the task file: {e}");
    }
    task_result(task, &out?)
}

#[cfg(windows)]
pub fn apply_logon(task: &Task, on: bool, root: &Path) -> R<()> {
    if !on {
        return apply(task, None, root);
    }
    write_logon(task, root)?;
    drop_fixed_name(task, root)
}

// The logon watcher is Windows only; elsewhere the daily sync task covers outside changes.
#[cfg(not(windows))]
pub fn apply_logon(_task: &Task, _on: bool, _root: &Path) -> R<()> {
    Ok(())
}

// The logon task fires only at the next logon, so a moved storage needs its watcher started now.
#[cfg(all(windows, not(test)))]
pub fn start_now(task: &Task, root: &Path) -> R<()> {
    if dev_build(task) {
        return Ok(());
    }
    crate::platform::windows::tray::start_headless(task.flag, root).map_err(|e| FmError::Internal { message: format!("Could not start the {}: {e}", task.what) })
}

#[cfg(any(not(windows), test))]
pub fn start_now(_task: &Task, _root: &Path) -> R<()> {
    Ok(())
}

#[cfg(windows)]
fn write(task: &Task, schedule: Option<&str>, root: &Path) -> R<()> {
    if schedule.is_some() && dev_build(task) {
        return Ok(());
    }
    let exe = app_exe()?;
    let args = args(task, schedule, &exe, root);
    // Querying first makes a missing task a success without parsing localized error text.
    if schedule.is_none() && !schtasks(&["/Query".into(), "/TN".into(), task_name(task, root)])?.status.success() {
        return Ok(());
    }
    task_result(task, &schtasks(&args)?)
}

#[cfg(windows)]
pub fn apply(task: &Task, schedule: Option<&str>, root: &Path) -> R<()> {
    write(task, schedule, root)?;
    drop_fixed_name(task, root)
}

#[cfg(not(windows))]
pub fn apply(task: &Task, schedule: Option<&str>, root: &Path) -> R<()> {
    // Hashed as spelled, unlike task_name, because these file systems can tell two paths apart by case.
    let spelled = root.to_string_lossy();
    let id = format!("ant-system-manager-{}-{}", task.flag.trim_start_matches('-'), hash(spelled.trim_end_matches('/')));
    let Some(schedule) = schedule else {
        return os_schedule::remove(&id);
    };
    if dev_build(task) {
        return Ok(());
    }
    let exe = app_exe()?;
    os_schedule::install(&Job::new(&id, &exe, task.flag, root, schedule, task.start)?)
}

// Once the fixed name is gone every later run finds nothing to do, so the move happens once.
#[cfg(windows)]
pub fn migrate(task: &Task, schedule: &str, root: &Path) -> R<()> {
    take_over(task, root, || fixed_name_arguments(task), || write(task, Some(schedule), root), |args| delete_fixed_name(task, args))
}

#[cfg(not(windows))]
pub fn migrate(_task: &Task, _schedule: &str, _root: &Path) -> R<()> {
    Ok(())
}

#[cfg(windows)]
pub fn migrate_logon(task: &Task, root: &Path) -> R<()> {
    take_over(task, root, || fixed_name_arguments(task), || write_logon(task, root), |args| delete_fixed_name(task, args))
}

#[cfg(not(windows))]
pub fn migrate_logon(_task: &Task, _root: &Path) -> R<()> {
    Ok(())
}

// A debug build has a console window, so a task pointing at it would open one at every logon.
fn dev_build(task: &Task) -> bool {
    if cfg!(debug_assertions) {
        eprintln!("Debug build: the scheduled {} is not created", task.what);
    }
    cfg!(debug_assertions)
}

fn app_exe() -> R<std::path::PathBuf> {
    std::env::current_exe().map_err(|e| FmError::Internal { message: format!("Could not find the app: {e}") })
}

#[cfg(windows)]
fn task_result(task: &Task, out: &std::process::Output) -> R<()> {
    if out.status.success() {
        return Ok(());
    }
    let detail = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(FmError::Internal { message: format!("Could not update the scheduled {}: {detail}", task.what) })
}

#[cfg(test)]
#[path = "scheduler_tests.rs"]
mod tests;
