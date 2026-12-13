// The transfer window for agent work, against a stand-in for the running app on a real loopback bridge.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::gate::Gate;
use super::tests::{call, ok, server};
use super::Server;
use crate::domain::error::FmError;
use crate::services::bridge::endpoint::{self, Endpoint};
use crate::services::bridge::server::{bind, serve};
use crate::services::bridge::{Reply, UiCall};
use crate::services::transfer;
use crate::test_support::{work, TempDir};

type Calls = Arc<Mutex<Vec<UiCall>>>;

fn bin(path: &Path) -> Result<(), String> {
    if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) }.map_err(|e| e.to_string())
}

fn tick_reply(call: &UiCall, cancel: bool) -> Reply {
    match call {
        UiCall::TransferStart { .. } => Ok(json!({ "id": 7 })),
        UiCall::TransferTick { .. } => Ok(json!({ "paused": false, "cancelled": cancel })),
        _ => Ok(Value::Null),
    }
}

// A stand-in window that records every call and answers ticks with `cancel`.
fn app_on(open: PathBuf, dir: &Path, cancel: bool) -> (PathBuf, Calls) {
    let (listener, port) = bind().unwrap();
    let token = endpoint::new_token().unwrap();
    let calls = Calls::default();
    let (seen, secret) = (calls.clone(), token.clone());
    std::thread::spawn(move || {
        serve(listener, secret, move || Some(open.clone()), move |c| {
            let reply = tick_reply(&c, cancel);
            seen.lock().unwrap().push(c);
            reply
        })
    });
    let file = endpoint::file(dir, Path::new("C:\\Apps\\fm.exe"));
    endpoint::write(&file, &Endpoint { port, token }).unwrap();
    (file, calls)
}

fn bridged(root: &Path, file: PathBuf) -> Server {
    let mut s = server(root);
    s.gate = Gate::Open;
    s.recycle = bin;
    s.bridge = Ok(file);
    s
}

fn kinds(calls: &Calls) -> Vec<&'static str> {
    calls
        .lock()
        .unwrap()
        .iter()
        .map(|c| match c {
            UiCall::TransferStart { .. } => "start",
            UiCall::TransferTick { .. } => "tick",
            UiCall::TransferEnd { .. } => "end",
            _ => "other",
        })
        .collect()
}

#[test]
fn a_delete_opens_the_window_reports_to_it_and_closes_it() {
    let dir = work("mcp-p-delete");
    let bridges = TempDir::new("mcp-p-delete-bridge");
    let (file, calls) = app_on(dir.path().to_path_buf(), bridges.path(), false);
    let s = bridged(dir.path(), file);
    fs::write(dir.path().join("100.WORK/02.B/notes.txt"), "x").unwrap();
    ok(&call(&s, "delete_file", json!({ "relParts": ["100.WORK", "02.B", "notes.txt"] })));
    assert!(!dir.path().join("100.WORK/02.B/notes.txt").exists());
    let seen = kinds(&calls);
    assert_eq!((seen.first(), seen.last()), (Some(&"start"), Some(&"end")), "{seen:?}");
    assert!(seen.contains(&"tick"), "{seen:?}");
    let started = calls.lock().unwrap()[0].clone();
    assert_eq!(started, UiCall::TransferStart { verb: "Deleting".to_string(), to: "Recycle Bin".to_string() });
}

#[test]
fn a_cancel_in_the_window_stops_the_work_and_comes_back_as_a_refusal() {
    let dir = work("mcp-p-cancel");
    let bridges = TempDir::new("mcp-p-cancel-bridge");
    let (file, calls) = app_on(dir.path().to_path_buf(), bridges.path(), true);
    let s = bridged(dir.path(), file);
    let outcome = s.transferring(dir.path(), "Moving", &[], "Dest", false, || {
        // The copy loop checks between chunks; waiting here stands for a long copy.
        let started = Instant::now();
        while transfer::checkpoint().is_ok() && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        transfer::checkpoint().map_err(|e| FmError::Internal { message: e.to_string() })
    });
    let Err(FmError::Internal { message }) = outcome else { panic!("{outcome:?}") };
    assert!(message.contains("cancelled this transfer") && message.contains("do not try it again"), "{message}");
    assert_eq!(kinds(&calls).last(), Some(&"end"));
}

#[test]
fn without_the_app_the_work_runs_silently() {
    let dir = work("mcp-p-closed");
    let bridges = TempDir::new("mcp-p-closed-bridge");
    let s = bridged(dir.path(), endpoint::file(bridges.path(), Path::new("C:\\Apps\\fm.exe")));
    fs::write(dir.path().join("100.WORK/02.B/notes.txt"), "x").unwrap();
    ok(&call(&s, "delete_file", json!({ "relParts": ["100.WORK", "02.B", "notes.txt"] })));
    assert!(!dir.path().join("100.WORK/02.B/notes.txt").exists());
    assert_eq!(s.transferring(dir.path(), "Copying", &[], "Dest", false, || Ok(5)).unwrap(), 5);
}
