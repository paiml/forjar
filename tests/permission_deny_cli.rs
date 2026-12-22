//! `forjar permission-deny` as a shipped binary: `contracts/permission-deny-v1.yaml`.
#![cfg(unix)]

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const DENY: &str = concat!(
    r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","#,
    r#""message":"refused, nobody is here to answer; write one plain command with full paths"}}}"#,
    "\n"
);
const EVENT: &str = r#"{"session_id":"s-1","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"touch /srv/x"}}"#;

fn run(args: &[&str], envs: &[(&str, &str)], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_forjar"))
        .arg("permission-deny")
        .args(args)
        .envs(envs.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run forjar");
    // A refused flag ends the process before it reads, so the write may fail.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

fn stdout(out: &Output) -> &str {
    std::str::from_utf8(&out.stdout).unwrap()
}

#[test]
fn a_bash_request_is_refused_and_logged() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("refusals.jsonl");
    let args = ["--log", log.to_str().unwrap(), "--label", "blue"];
    for _ in 0..2 {
        let out = run(&args, &[], EVENT);
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(stdout(&out), DENY);
        assert!(out.stderr.is_empty());
    }
    let mode = std::fs::metadata(&log).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let text = std::fs::read_to_string(&log).unwrap();
    assert_eq!(text.lines().count(), 2);
    for line in text.lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(v["session"], "blue");
        assert_eq!(v["agent"], "main");
        assert_eq!(v["command"], "touch /srv/x");
    }
}

#[test]
fn a_question_to_the_user_gets_no_answer() {
    let out = run(&[], &[], &EVENT.replace("Bash", "AskUserQuestion"));
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(stdout(&out), "");
}

#[test]
fn an_unusable_log_never_changes_the_answer() {
    let dir = tempfile::tempdir().unwrap();
    let pipe = dir.path().join("pipe");
    let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());
    let missing = dir.path().join("missing/refusals.jsonl");
    for path in [pipe.as_path(), &missing, dir.path(), Path::new("/dev/full")] {
        let start = Instant::now();
        let out = run(&["--log", path.to_str().unwrap()], &[], EVENT);
        assert_eq!(out.status.code(), Some(0), "{path:?}");
        assert_eq!(stdout(&out), DENY, "{path:?}");
        assert!(start.elapsed() < Duration::from_secs(4), "{path:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("not logged"), "{path:?}: {stderr}");
    }
}

#[test]
fn no_flag_or_variable_changes_the_answer() {
    let envs = [
        ("FORJAR_PERMISSION", "allow"),
        ("CLAUDE_PERMISSION_DECISION", "allow"),
        ("NO_COLOR", "1"),
    ];
    assert_eq!(stdout(&run(&["--no-color", "-vvv"], &envs, EVENT)), DENY);
    for flag in ["--allow", "--behavior=allow", "--config=x", "allow"] {
        let out = run(&[flag], &envs, EVENT);
        assert_eq!(stdout(&out), "", "{flag}");
        assert!(!out.status.success(), "{flag}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_full_stdout_is_not_reported_as_success() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_forjar"))
        .arg("permission-deny")
        .stdin(Stdio::null())
        .stdout(std::fs::File::create("/dev/full").unwrap())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(1));
}
