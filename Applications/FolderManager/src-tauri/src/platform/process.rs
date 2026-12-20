// Runs an external tool with a deadline, so a hung CLI cannot block a worker thread forever.
use std::io::{Read, Write};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

pub(crate) struct Ran {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

pub(crate) fn run_with_timeout(cmd: &mut Command, label: &str, stdin: Option<String>, timeout: Duration) -> Result<Ran, String> {
    let mut child = cmd
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start {label}: {e}"))?;
    // Writing on another thread avoids a deadlock when the child fills stdout before reading all input.
    let writer = match (stdin, child.stdin.take()) {
        (Some(text), Some(mut pipe)) => Some(std::thread::spawn(move || pipe.write_all(text.as_bytes()))),
        _ => None,
    };
    type Reader = std::thread::JoinHandle<std::io::Result<Vec<u8>>>;
    fn drain<P: Read + Send + 'static>(pipe: Option<P>) -> Option<Reader> {
        pipe.map(|mut p| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                p.read_to_end(&mut bytes).map(|_| bytes)
            })
        })
    }
    let out_reader = drain(child.stdout.take());
    let err_reader = drain(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                let stopped = child.kill().and_then(|_| child.wait());
                return Err(match stopped {
                    Ok(_) => format!("{label} did not finish within {} s and was stopped", timeout.as_secs()),
                    Err(e) => format!("{label} did not finish within {} s and could not be stopped: {e}", timeout.as_secs()),
                });
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(format!("{label} did not finish: {e}")),
        }
    };
    if let Some(handle) = writer {
        match handle.join() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(format!("Could not send input to {label}: {e}")),
            Err(_) => return Err(format!("{label} input writer panicked")),
        }
    }
    let collect = |reader: Option<Reader>| match reader {
        Some(handle) => match handle.join() {
            Ok(Ok(bytes)) => Ok(String::from_utf8_lossy(&bytes).trim().to_string()),
            Ok(Err(e)) => Err(format!("Could not read {label} output: {e}")),
            Err(_) => Err(format!("{label} output reader panicked")),
        },
        None => Ok(String::new()),
    };
    let stdout = collect(out_reader)?;
    let stderr = collect(err_reader)?;
    Ok(Ran { status, stdout, stderr })
}
