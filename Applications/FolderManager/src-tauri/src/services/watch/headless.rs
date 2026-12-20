// The `--watch <root>` mode: started without the GUI, it hosts every watched storage or hands its own to the host.
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use super::host::Watchers;
use super::{guard, tray};
use crate::domain::error::{FmError, R};

const HANDOFF_WAIT: Duration = Duration::from_secs(60);

#[derive(Debug)]
enum Role {
    Host(File),
    Joined,
}

// Every logon task starts its own `--watch`, so all but the first only queue their storage for the one tray.
fn role(dir: &Path, root: &Path, wait: Duration) -> R<Role> {
    guard::enqueue(dir, root)?;
    let until = Instant::now() + wait;
    loop {
        if let Some(host) = guard::host(dir)? {
            return Ok(Role::Host(host));
        }
        if !guard::queued(dir, root) {
            return Ok(Role::Joined);
        }
        if Instant::now() >= until {
            guard::dequeue(dir, root)?;
            return Err(FmError::Internal { message: "the running watcher did not take the storage".to_string() });
        }
        thread::sleep(Duration::from_millis(100));
    }
}

// A storage that was moved or deleted is left alone; its logon task is stale, not broken.
pub fn run_headless(start: Option<OsString>) -> i32 {
    let Some(path) = start.map(PathBuf::from) else {
        eprintln!("--watch needs the path of an ANT storage");
        return 1;
    };
    if !path.is_dir() {
        return 0;
    }
    let Some(root) = crate::infra::scan::find_root(&path) else {
        eprintln!("{} is not an ANT storage", path.display());
        return 1;
    };
    let started = guard::guard_dir().and_then(|dir| {
        drop(guard::acquire(&dir, &root)?);
        role(&dir, &root, HANDOFF_WAIT).map(|role| (dir, role))
    });
    let (dir, _host) = match started {
        Ok((_, Role::Joined)) => return 0,
        Ok((dir, Role::Host(host))) => (dir, host),
        Err(e) => {
            crate::log_error!("Watch not started: {e}");
            return 1;
        }
    };
    let mut watchers = Watchers::new(dir);
    watchers.poll();
    tray::show(&mut watchers);
    watchers.wait();
    i32::from(watchers.failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{work, TempDir};

    #[test]
    fn a_second_watcher_on_the_same_storage_fails_fast() {
        let dir = work("watch-guard");
        let guards = guard::guard_dir().unwrap();
        let held = guard::acquire(&guards, dir.path()).unwrap();
        let started = std::time::Instant::now();
        assert_eq!(run_headless(Some(dir.path().into())), 1);
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        drop(held);
        std::fs::remove_file(guards.join(guard::guard_name(dir.path()))).unwrap();
    }

    #[test]
    fn a_missing_or_unknown_storage_is_not_watched() {
        let gone = TempDir::new("watch-gone");
        assert_eq!(run_headless(Some(gone.path().join("Moved").into())), 0);
        assert_eq!(run_headless(Some(gone.path().into())), 1);
        assert_eq!(run_headless(None), 1);
    }

    #[test]
    fn the_first_watcher_hosts_and_the_next_one_hands_its_storage_over() {
        let guards = TempDir::new("watch-role");
        let (a, b) = (Path::new(r"D:\A"), Path::new(r"D:\B"));
        let Role::Host(host) = role(guards.path(), a, HANDOFF_WAIT).unwrap() else { panic!("not the host") };
        let dir = guards.path().to_path_buf();
        let drainer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            guard::drain(&dir)
        });
        assert!(matches!(role(guards.path(), b, HANDOFF_WAIT).unwrap(), Role::Joined));
        assert_eq!(drainer.join().unwrap().len(), 2);
        drop(host);
    }

    #[test]
    fn a_host_that_never_takes_the_storage_times_out_and_drops_the_request() {
        let guards = TempDir::new("watch-role-late");
        let _host = guard::host(guards.path()).unwrap().unwrap();
        let root = Path::new(r"D:\Late");
        let err = role(guards.path(), root, Duration::from_millis(300)).err().unwrap();
        assert!(err.to_string().contains("did not take"), "{err}");
        assert!(!guard::queued(guards.path(), root));
    }
}
