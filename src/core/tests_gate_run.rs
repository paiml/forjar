//! Fail-closed cases for reading a gate verdict. Each planted fault must read
//! UNMEASURED (exit 2); only a well-formed agreeing verdict may PASS.

use super::gate_run::{read_verdict, Outcome, Verdict};

const PASS: &str = "GATE g PASS predicate=p left=1 op=le right=8000";
const FAIL: &str = "GATE g FAIL predicate=p left=9000 op=le right=8000";
const UNM: &str = "GATE g UNMEASURED reason=step-nonzero-exit step=size";

fn read(code: Option<i32>, out: &str) -> Verdict {
    read_verdict("g", code, out.as_bytes())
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

#[test]
fn pass_fail_and_unmeasured_map_to_exit_codes() {
    for (code, line, outcome) in [
        (0, PASS, Outcome::Pass),
        (1, FAIL, Outcome::Fail),
        (2, UNM, Outcome::Unmeasured),
    ] {
        let v = read(Some(code), &format!("{line}\n"));
        assert_eq!(
            (v.outcome, v.exit_code(), v.line.as_str()),
            (outcome, code, line)
        );
    }
}

#[test]
fn no_or_two_verdict_lines_are_unmeasured() {
    unmeasured(&read(Some(0), ""), "verdict-missing");
    unmeasured(&read(Some(0), "hello\n"), "verdict-missing");
    unmeasured(
        &read(Some(0), &format!("{PASS}\n{PASS}\n")),
        "verdict-missing",
    );
}

#[test]
fn line_that_contradicts_the_exit_code_is_unmeasured() {
    for (code, line) in [(1, PASS), (0, FAIL), (2, PASS), (0, UNM)] {
        unmeasured(&read(Some(code), line), "contradicts");
    }
}

#[test]
fn unknown_exit_code_or_signal_is_unmeasured() {
    unmeasured(&read(Some(3), PASS), "unknown-exit-code");
    unmeasured(&read(Some(-1), PASS), "unknown-exit-code");
    unmeasured(&read(None, PASS), "killed-by-signal");
}

#[test]
fn wrong_gate_id_is_unmeasured() {
    unmeasured(
        &read(Some(0), &PASS.replace("GATE g", "GATE h")),
        "verdict-missing",
    );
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
        unmeasured(&read(Some(0), bad), "verdict-missing");
    }
}

#[test]
fn non_utf8_output_is_unmeasured() {
    unmeasured(&read_verdict("g", Some(0), b"\xff\n"), "verdict-malformed");
}
