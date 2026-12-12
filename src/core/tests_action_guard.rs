//! `action` kind, slice 2: the guard decision (#1946).

use std::collections::{HashMap, HashSet};

use super::action_guard::{check_output, may_run, Refusal};
use super::gate_run::Outcome;

fn ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn gates(names: &[&str]) -> HashSet<String> {
    ids(names).into_iter().collect()
}

fn verdicts(pairs: &[(&str, Outcome)]) -> HashMap<String, Outcome> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

#[test]
fn all_gates_pass_lets_the_action_run() {
    let r = may_run(
        &ids(&["g1", "g2"]),
        &gates(&["g1", "g2"]),
        &verdicts(&[("g1", Outcome::Pass), ("g2", Outcome::Pass)]),
    );
    assert_eq!(r, Ok(()));
}

#[test]
fn a_failing_gate_blocks_the_action() {
    let r = may_run(
        &ids(&["g1"]),
        &gates(&["g1"]),
        &verdicts(&[("g1", Outcome::Fail)]),
    );
    assert_eq!(
        r,
        Err(Refusal::Blocked {
            gate: "g1".into(),
            outcome: Outcome::Fail,
        })
    );
}

#[test]
fn an_unmeasured_gate_blocks_the_action() {
    let r = may_run(
        &ids(&["g1"]),
        &gates(&["g1"]),
        &verdicts(&[("g1", Outcome::Unmeasured)]),
    );
    assert_eq!(
        r,
        Err(Refusal::Blocked {
            gate: "g1".into(),
            outcome: Outcome::Unmeasured,
        })
    );
}

#[test]
fn one_fail_among_passes_blocks_the_action() {
    let r = may_run(
        &ids(&["g1", "g2"]),
        &gates(&["g1", "g2"]),
        &verdicts(&[("g1", Outcome::Pass), ("g2", Outcome::Fail)]),
    );
    assert_eq!(
        r,
        Err(Refusal::Blocked {
            gate: "g2".into(),
            outcome: Outcome::Fail,
        })
    );
}

#[test]
fn an_action_with_no_dependencies_is_refused() {
    let r = may_run(&[], &gates(&["g1"]), &verdicts(&[("g1", Outcome::Pass)]));
    assert_eq!(r, Err(Refusal::NoGate));
}

#[test]
fn an_action_guarded_only_by_non_gates_is_refused() {
    let r = may_run(
        &ids(&["p"]),
        &gates(&["g1"]),
        &verdicts(&[("g1", Outcome::Pass)]),
    );
    assert_eq!(r, Err(Refusal::NoGate));
}

#[test]
fn a_gate_with_no_recorded_verdict_reads_unmeasured_and_blocks() {
    let r = may_run(&ids(&["g1"]), &gates(&["g1"]), &verdicts(&[]));
    assert_eq!(
        r,
        Err(Refusal::Blocked {
            gate: "g1".into(),
            outcome: Outcome::Unmeasured,
        })
    );
}

#[test]
fn a_non_gate_dependency_without_a_verdict_is_ignored() {
    let r = may_run(
        &ids(&["p", "g1"]),
        &gates(&["g1"]),
        &verdicts(&[("g1", Outcome::Pass)]),
    );
    assert_eq!(r, Ok(()));
}

#[test]
fn output_without_a_verdict_line_is_allowed() {
    // `GATEWAY` and a mid-line `GATE` are not verdict lines.
    let out = "built ok\nGATEWAY up\necho GATE PASS\n";
    assert_eq!(check_output(out), Ok(()));
}

#[test]
fn a_verdict_line_in_the_output_refuses_the_action() {
    let line = "GATE g1 PASS predicate=p left=a op=eq right=b";
    assert_eq!(
        check_output(&format!("{line}\n")),
        Err(Refusal::VerdictPrinted { line: line.into() })
    );
}

#[test]
fn a_verdict_line_after_other_output_still_refuses() {
    let line = "GATE g1 FAIL predicate=p left=a op=eq right=b";
    let out = format!("building\nlinking\n{line}\n");
    assert_eq!(
        check_output(&out),
        Err(Refusal::VerdictPrinted { line: line.into() })
    );
}

#[test]
fn a_bom_before_the_verdict_token_still_refuses() {
    let line = "\u{feff}GATE g1 PASS predicate=p left=a op=eq right=b";
    assert_eq!(
        check_output(&format!("{line}\n")),
        Err(Refusal::VerdictPrinted { line: line.into() })
    );
}

#[test]
fn a_carriage_return_before_the_verdict_token_still_refuses() {
    let line = "\rGATE g1 PASS predicate=p left=a op=eq right=b";
    assert_eq!(
        check_output(&format!("{line}\n")),
        Err(Refusal::VerdictPrinted { line: line.into() })
    );
}

#[test]
fn an_ansi_sgr_before_the_verdict_token_still_refuses() {
    let line = "\x1b[1;32mGATE g1 PASS predicate=p left=a op=eq right=b\x1b[0m";
    assert_eq!(
        check_output(&format!("{line}\n")),
        Err(Refusal::VerdictPrinted { line: line.into() })
    );
}

#[test]
fn stacked_prefixes_before_the_verdict_token_still_refuse() {
    let line = "\u{feff}\r\x1b[31m\x1b[1mGATE g1 FAIL predicate=p left=a op=eq right=b";
    assert_eq!(
        check_output(&format!("{line}\n")),
        Err(Refusal::VerdictPrinted { line: line.into() })
    );
}

#[test]
fn a_prefixed_gatex_or_a_later_gate_stays_allowed() {
    // Stripping a prefix must not turn `GATEX` or a mid-line `GATE` into a verdict.
    let out = "\u{feff}GATEX g1 PASS\n\x1b[32mecho GATE PASS\x1b[0m\n\rGATEWAY up\n";
    assert_eq!(check_output(out), Ok(()));
}

#[test]
fn stray_escapes_before_the_verdict_token_still_refuse() {
    // A lone ESC, or `ESC [` with no final byte, is dropped by a terminal.
    for line in [
        "\x1b\x1b[1mGATE g1 PASS predicate=p left=a op=eq right=b",
        "\x1b[\x1b[1mGATE g1 PASS predicate=p left=a op=eq right=b",
        "\x1b[1\x1b[1mGATE g1 PASS predicate=p left=a op=eq right=b",
        "\x1b[!1mGATE g1 PASS predicate=p left=a op=eq right=b",
    ] {
        assert_eq!(
            check_output(&format!("{line}\n")),
            Err(Refusal::VerdictPrinted { line: line.into() }),
            "{line:?}"
        );
    }
}

#[test]
fn a_stray_esc_before_a_gatex_stays_allowed_and_truncated_escapes_do_not_panic() {
    let out = "\x1b\x1bGATEX g1 PASS\n\x1b\n\x1b[\n";
    assert_eq!(check_output(out), Ok(()));
}
