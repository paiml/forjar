//! forjar#1744 (R32 FS-0411-LR, spec row 5): a failed clean-room smoke leaves
//! the pre-release unpromoted and writes one line to ESCALATIONS.md. A passing
//! smoke writes nothing. Missing arguments are a usage error.

use std::process::Command;

fn escalate(args: &[&str]) -> std::process::Output {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/r32-escalate-smoke.sh");
    Command::new("bash")
        .arg(script)
        .args(args)
        .output()
        .expect("run escalate script")
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

#[test]
fn passing_smoke_writes_no_escalation() {
    let dir = scratch("r32-escalate-pass");
    let log = dir.join("ESCALATIONS.md");
    let out = escalate(&["build-abc1234", "pass", log.to_str().unwrap()]);
    assert!(out.status.success(), "a passing smoke must exit 0");
    assert!(!log.exists(), "a passing smoke must not write ESCALATIONS");
}

#[test]
fn failed_smoke_writes_one_escalation_line() {
    let dir = scratch("r32-escalate-fail");
    let log = dir.join("ESCALATIONS.md");
    let out = escalate(&["build-abc1234", "fail", log.to_str().unwrap()]);
    assert!(out.status.success(), "a recorded escalation must exit 0");
    let text = std::fs::read_to_string(&log).expect("ESCALATIONS written");
    assert_eq!(text.lines().count(), 1, "exactly one escalation line");
    assert!(text.contains("build-abc1234"), "line names the build tag");
    assert!(text.contains("smoke failed"), "line states the failure");
}

#[test]
fn failed_smoke_appends_to_existing_log() {
    let dir = scratch("r32-escalate-append");
    let log = dir.join("ESCALATIONS.md");
    std::fs::write(&log, "earlier entry\n").expect("seed log");
    let out = escalate(&["build-def5678", "fail", log.to_str().unwrap()]);
    assert!(out.status.success());
    let text = std::fs::read_to_string(&log).expect("log readable");
    assert!(text.starts_with("earlier entry\n"), "existing lines kept");
    assert!(text.contains("build-def5678"));
}

#[test]
fn missing_arguments_is_a_usage_error() {
    let out = escalate(&["build-abc1234"]);
    assert_eq!(out.status.code(), Some(2), "usage error exits 2");
}
