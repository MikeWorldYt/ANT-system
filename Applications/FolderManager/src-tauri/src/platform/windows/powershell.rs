// Hidden, time-limited PowerShell for the shell tasks std has no API for.
use std::time::Duration;

use super::system::system_tool;
use crate::platform::process::{run_with_timeout, Ran};

pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// Paths travel as environment variables and stdin, never inside the script text.
pub(crate) fn run_powershell(
    script: &str,
    env: &[(&str, &std::ffi::OsStr)],
    stdin: Option<String>,
    timeout: Duration,
) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let exe = system_tool(r"WindowsPowerShell\v1.0\powershell.exe").map_err(|e| format!("Could not start PowerShell: {e}"))?;
    let mut cmd = Command::new(exe);
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]).envs(env.iter().copied()).creation_flags(CREATE_NO_WINDOW);
    // A shell dialog nobody answers would otherwise block this thread forever.
    let Ran { status, stdout, stderr } = run_with_timeout(&mut cmd, "PowerShell", stdin, timeout)?;
    if status.success() {
        return Ok(stdout);
    }
    let detail = if stdout.is_empty() { stderr } else { stdout };
    Err(format!("PowerShell failed ({status}): {detail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "starts PowerShell"]
    fn run_powershell_stops_a_child_that_outlives_the_timeout() {
        let started = std::time::Instant::now();
        let err = run_powershell("Start-Sleep -Seconds 60", &[], None, Duration::from_secs(2)).unwrap_err();
        assert!(err.contains("did not finish within 2 s"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(20));
    }
}
