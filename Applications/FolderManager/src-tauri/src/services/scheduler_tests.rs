// Task names, schtasks arguments, last run results and the move from the fixed task names.
use std::cell::RefCell;

use super::*;

const TASK: Task = Task { name: "ANT Test", flag: "--backup", start: "12:00", what: "backup" };
const EXE: &str = "C:/App/fm.exe";

fn name_in(args: &[String]) -> String {
    let at = args.iter().position(|a| a == "/TN").unwrap();
    args[at + 1].clone()
}

#[test]
fn each_storage_gets_its_own_task_and_turns_off_only_that_one() {
    let one = args(&TASK, Some("DAILY"), Path::new(EXE), Path::new("D:/One"));
    let two = args(&TASK, Some("DAILY"), Path::new(EXE), Path::new("D:/Two"));
    assert_ne!(name_in(&one), name_in(&two));
    assert!(name_in(&one).starts_with("ANT Test "), "{}", name_in(&one));
    assert_eq!(args(&TASK, None, Path::new(EXE), Path::new("D:/One")), ["/Delete", "/F", "/TN", &name_in(&one)]);
}

#[test]
fn a_drive_root_reaches_the_app_with_its_backslash() {
    let run = args(&TASK, Some("DAILY"), Path::new(EXE), Path::new("D:\\"));
    let at = run.iter().position(|a| a == "/TR").unwrap();
    assert_eq!(run[at + 1], r#""C:/App/fm.exe" --backup "D:\\""#);
    assert!(logon_xml(&TASK, "PC\\Ana", Path::new(EXE), Path::new("D:\\")).contains(r#"<Arguments>--backup "D:\\"</Arguments>"#));
    assert_eq!(args(&TASK, Some("DAILY"), Path::new(EXE), Path::new("D:/One"))[at + 1], r#""C:/App/fm.exe" --backup "D:/One""#);
    assert!(runs_on(&TASK, r#"--backup "D:\\""#, Path::new("D:\\")));
}

#[test]
fn a_failed_last_run_is_reported_and_a_task_not_run_yet_is_not() {
    let backup = Task { name: "ANT B", what: "backup", ..TASK };
    let sync = Task { name: "ANT S", what: "sync", ..TASK };
    let root = Path::new("D:\\");
    let output = format!("{}=1\r\n{}=267011\r\n", task_name(&backup, root), task_name(&sync, root));
    let found = problems_in(&[&backup, &sync], root, &output);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("scheduled backup") && found[0].contains("0x1"), "{}", found[0]);
    assert_eq!(problems_in(&[&backup], root, ""), Vec::<String>::new());
}

#[test]
fn two_spellings_of_one_storage_share_a_task() {
    assert_eq!(task_name(&TASK, Path::new("D:/One")), task_name(&TASK, Path::new(r"d:\one\")));
}

fn steps(stored: Option<&str>, root: &str, create: R<()>) -> (Vec<String>, R<()>) {
    let log = RefCell::new(Vec::new());
    let result = take_over(
        &TASK,
        Path::new(root),
        || Ok(stored.map(String::from)),
        || {
            log.borrow_mut().push("create".to_string());
            create
        },
        |args| {
            log.borrow_mut().push(args.join(" "));
            Ok(())
        },
    );
    (log.into_inner(), result)
}

#[test]
fn the_fixed_name_of_this_storage_moves_new_task_first() {
    let (log, result) = steps(Some(r#"--backup "D:\One""#), "D:/One", Ok(()));
    assert_eq!(log, ["create", "/Delete /F /TN ANT Test"]);
    assert!(result.is_ok());
}

#[test]
fn with_the_fixed_name_gone_nothing_runs_again() {
    assert_eq!(steps(None, "D:/One", Ok(())).0, Vec::<String>::new());
}

#[test]
fn the_fixed_name_of_another_storage_stays() {
    for stored in [r#"--backup "D:\Two""#, r#"--backup "D:\One Two""#, r#"--sync "D:\One""#] {
        assert_eq!(steps(Some(stored), "D:/One", Ok(())).0, Vec::<String>::new(), "{stored}");
    }
}

#[test]
fn a_failed_new_task_keeps_the_fixed_name() {
    let refused = Err(FmError::Internal { message: "refused".to_string() });
    let (log, result) = steps(Some(r#"--backup "D:\One""#), "D:/One", refused);
    assert_eq!(log, ["create"]);
    assert!(result.is_err());
}
