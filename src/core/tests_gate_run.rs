//! Fail-closed cases for running a gate script. Each planted fault must read
//! UNMEASURED (exit 2); only a well-formed agreeing verdict may PASS.

use super::gate_run::{run_gate, Outcome, Verdict};
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const PASS: &str = "GATE g PASS predicate=p left=1 op=le right=8000";
const FAIL: &str = "GATE g FAIL predicate=p left=9000 op=le right=8000";
const UNM: &str = "GATE g UNMEASURED reason=step-nonzero-exit step=size";

// Writing then exec'ing from parallel tests races on ETXTBSY; serialise.
static EXEC: Mutex<()> = Mutex::new(());

fn run_for(body: &str, secs: u64) -> Verdict {
    let _g = EXEC.lock().unwrap_or_else(|e| e.into_inner());
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("g.sh");
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    run_gate("g", &p, Duration::from_secs(secs))
}

fn run(body: &str) -> Verdict {
    run_for(body, 10)
}

fn unmeasured(v: &Verdict, reason: &str) {
    assert_eq!(v.outcome, Outcome::Unmeasured, "{v:?}");
    assert_eq!(v.exit_code(), 2);
    assert!(
        v.line.starts_with("GATE g UNMEASURED reason="),
        "{}",
        v.line
    );
    assert!(v.line.contains(reason), "{}", v.line);
}

fn shape(v: &Verdict) -> (Outcome, i32, &str) {
    (v.outcome, v.exit_code(), v.line.as_str())
}

#[test]
fn pass_fail_and_unmeasured_map_to_exit_codes() {
    let v = run(&format!("echo '{PASS}'; exit 0"));
    assert_eq!(shape(&v), (Outcome::Pass, 0, PASS));
    let v = run(&format!("echo '{FAIL}'; exit 1"));
    assert_eq!(shape(&v), (Outcome::Fail, 1, FAIL));
    let v = run(&format!("echo '{UNM}'; exit 2"));
    assert_eq!(shape(&v), (Outcome::Unmeasured, 2, UNM));
}

#[test]
fn nothing_is_cached_between_runs() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("in");
    let body = format!(
        "if [ -f {} ]; then echo '{FAIL}'; exit 1; fi; echo '{PASS}'",
        f.display()
    );
    assert_eq!(run(&body).outcome, Outcome::Pass);
    std::fs::write(&f, "x").unwrap();
    assert_eq!(run(&body).outcome, Outcome::Fail);
}

#[test]
fn missing_script_is_unmeasured() {
    let d = tempfile::tempdir().unwrap();
    let v = run_gate("g", &d.path().join("none.sh"), Duration::from_secs(5));
    unmeasured(&v, "script-cannot-start");
}

#[test]
fn script_that_is_not_executable_is_unmeasured() {
    let _g = EXEC.lock().unwrap_or_else(|e| e.into_inner());
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("g.sh");
    std::fs::write(&p, format!("#!/bin/sh\necho '{PASS}'\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
    let v = run_gate("g", &p, Duration::from_secs(5));
    unmeasured(&v, "script-cannot-start");
}

#[test]
fn no_verdict_line_is_unmeasured() {
    unmeasured(&run("exit 0"), "verdict-missing");
    unmeasured(&run("echo hello; exit 0"), "verdict-missing");
}

#[test]
fn two_verdict_lines_are_unmeasured() {
    let v = run(&format!("echo '{PASS}'; echo '{PASS}'; exit 0"));
    unmeasured(&v, "verdict-missing");
}

#[test]
fn line_that_contradicts_the_exit_code_is_unmeasured() {
    unmeasured(&run(&format!("echo '{PASS}'; exit 1")), "contradicts");
    unmeasured(&run(&format!("echo '{FAIL}'; exit 0")), "contradicts");
    unmeasured(&run(&format!("echo '{PASS}'; exit 2")), "contradicts");
}

#[test]
fn unknown_exit_code_is_unmeasured() {
    unmeasured(&run(&format!("echo '{PASS}'; exit 3")), "unknown-exit-code");
}

#[test]
fn signal_death_is_unmeasured() {
    let v = run(&format!("echo '{PASS}'; kill -KILL $$"));
    unmeasured(&v, "killed-by-signal");
}

#[test]
fn timeout_is_unmeasured_and_kills_the_script() {
    let t = Instant::now();
    let v = run_for(&format!("echo '{PASS}'; exec sleep 30"), 1);
    unmeasured(&v, "timeout");
    assert!(t.elapsed() < Duration::from_secs(20));
}

#[test]
fn wrong_gate_id_is_unmeasured() {
    let other = PASS.replace("GATE g", "GATE h");
    unmeasured(&run(&format!("echo '{other}'")), "verdict-missing");
}

#[test]
fn malformed_lines_are_unmeasured() {
    for bad in [
        "GATE g PASS predicate=p left=1 op=le",
        "GATE g PASS predicate=p left=1 op=le right=8000 extra=1",
        "GATE g PASS predicate=p  left=1 op=le right=8000",
        "GATE g PASS predicate=p left=a;b op=le right=8000",
        "GATE g PASS left=1 predicate=p op=le right=8000",
        "GATE g PASS predicate=p left= op=le right=8000",
        "GATE g MAYBE predicate=p left=1 op=le right=8000",
        "GATE g UNMEASURED reason=x",
        "GATE g",
        "gate g PASS predicate=p left=1 op=le right=8000",
    ] {
        unmeasured(&run(&format!("echo '{bad}'; exit 0")), "verdict-missing");
    }
}

#[test]
fn non_utf8_output_is_unmeasured() {
    unmeasured(&run("printf '\\377\\n'; exit 0"), "verdict-malformed");
}
