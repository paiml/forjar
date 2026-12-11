//! Binary-level tests for `forjar pool plan`: the built binary with piped stdin.

use std::io::Write;
use std::process::{Command, Output, Stdio};

const FLAGS: [&str; 6] = [
    "--max-seats",
    "10",
    "--max-seats-per-labels",
    "5",
    "--max-launch-per-tick",
    "3",
];

/// Run `forjar pool plan` with `stdin` piped in; never inherits the parent's stdin.
fn plan(stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_forjar"))
        .args(["pool", "plan"])
        .args(FLAGS)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn forjar");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(stdin.as_bytes())
        .expect("write stdin");
    child.wait_with_output().expect("wait forjar")
}

#[test]
fn empty_snapshot_plans_nothing_and_exits_zero() {
    let out = plan(r#"{"queue":[],"seats":[]}"#);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
}

#[test]
fn queued_job_reaches_the_planner_through_the_dispatch_arm() {
    let out =
        plan(r#"{"queue":[{"labels":" Linux, X64 ","queued":2,"oldest_age_secs":0}],"seats":[]}"#);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<serde_json::Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).expect("one JSON action per line"))
        .collect();
    assert_eq!(lines.len(), 1, "{stdout}");
    assert_eq!(lines[0]["action"], "launch");
    assert_eq!(lines[0]["labels"], "linux,x64");
    assert_eq!(lines[0]["count"], 2);
}

#[test]
fn malformed_json_exits_with_the_validation_class_and_a_parse_message() {
    let out = plan("{not json");
    // ErrorClass::Validation exits 3 (generic errors exit 1).
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("pool plan: bad snapshot"),
        "stderr was: {stderr}"
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
}

#[test]
fn empty_stdin_is_a_parse_error_not_an_empty_plan() {
    let out = plan("");
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("bad snapshot"));
}
