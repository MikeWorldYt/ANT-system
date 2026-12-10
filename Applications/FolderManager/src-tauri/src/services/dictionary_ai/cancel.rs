// Tracks the dictionary builds in flight, so the window's Cancel button can stop the one running for its folder.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::domain::error::{internal, R};

static RUNNING: Mutex<Vec<(String, Arc<AtomicBool>)>> = Mutex::new(Vec::new());

fn running() -> std::sync::MutexGuard<'static, Vec<(String, Arc<AtomicBool>)>> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Job {
    key: String,
    flag: Arc<AtomicBool>,
}

impl Job {
    // One build per folder: a second one would race the first for the same work folder.
    pub fn begin(folder: &[String]) -> R<Job> {
        let key = folder.join("/");
        let mut all = running();
        if all.iter().any(|(k, _)| *k == key) {
            return Err(internal("A dictionary build is already running for this folder"));
        }
        let flag = Arc::new(AtomicBool::new(false));
        all.push((key.clone(), flag.clone()));
        Ok(Job { key, flag })
    }

    pub fn cancelled(&self) -> bool {
        self.flag.load(Ordering::Relaxed)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        running().retain(|(k, _)| *k != self.key);
    }
}

pub fn cancel(folder: &[String]) -> bool {
    let key = folder.join("/");
    running().iter().find(|(k, _)| *k == key).map(|(_, flag)| flag.store(true, Ordering::Relaxed)).is_some()
}
