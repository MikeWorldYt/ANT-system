// PDFs and videos are drawn by child processes; only a few run at once and a stuck one is killed, so a big folder can never pile them up.
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

// Far above a normal page or frame (a quarter to half a second); past it the drawing is given up.
pub const TIMEOUT: Duration = Duration::from_secs(20);
// Each child is a whole process that may use the GPU, so a folder of hundreds of PDFs waits its turn instead of starting them all.
const MAX_RUNNING: usize = 2;
const POLL: Duration = Duration::from_millis(15);

static RUNNING: Mutex<usize> = Mutex::new(0);
static FREED: Condvar = Condvar::new();

fn running() -> MutexGuard<'static, usize> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner())
}

struct Slot;

impl Slot {
    fn take() -> Slot {
        let mut count = running();
        while *count >= MAX_RUNNING {
            count = FREED.wait(count).unwrap_or_else(|e| e.into_inner());
        }
        *count += 1;
        Slot
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        *running() -= 1;
        FREED.notify_one();
    }
}

// The child's output when it ends well within the timeout; None when it fails, cannot start or is killed for taking too long.
pub fn stdout_of(mut command: Command, limit: Duration) -> Option<Vec<u8>> {
    let _slot = Slot::take();
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut pipe = child.stdout.take()?;
    // Read apart from the wait, so a child filling its pipe never stalls before the deadline is checked.
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        pipe.read_to_end(&mut out).map(|_| out)
    });
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            waited => {
                if let Err(e) = waited {
                    crate::log_error!("Could not wait for a thumbnail helper: {e}");
                }
                crate::log_error!("A thumbnail helper was stopped after {limit:?}");
                if let Err(e) = child.kill().and_then(|()| child.wait().map(|_| ())) {
                    crate::log_error!("Could not stop a thumbnail helper: {e}");
                }
                break None;
            }
        }
    };
    let out = reader.join().ok()?.ok()?;
    status.filter(|s| s.success()).map(|_| out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("cmd");
        command.args(["/C", script]);
        command
    }

    #[test]
    fn a_child_that_ends_well_gives_its_output_and_a_failed_one_none() {
        assert_eq!(stdout_of(shell("echo hi"), TIMEOUT).as_deref(), Some(&b"hi\r\n"[..]));
        assert_eq!(stdout_of(shell("exit 3"), TIMEOUT), None);
        assert_eq!(stdout_of(Command::new("no-such-helper-anywhere"), TIMEOUT), None);
    }

    #[test]
    fn a_child_past_its_limit_is_killed_and_gives_none() {
        let start = Instant::now();
        let mut ping = Command::new("ping");
        ping.args(["-n", "30", "127.0.0.1"]);
        assert_eq!(stdout_of(ping, Duration::from_millis(300)), None);
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
    }
}
