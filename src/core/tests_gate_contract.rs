//! Reading a gate contract's bounds: the summed time budget, the params flag,
//! and fail-closed refusal of any contract this slice cannot read.

use super::gate_contract::{parse_contract, read_contract, GateContract};
use super::gate_run::{run_timeout, Outcome};
use std::time::Duration;

fn contract(measure: &str, params: &str) -> String {
    format!("schema: gate-contract/v1\nid: g\nasks: Is it small?\n{params}measure:\n{measure}\n")
}

fn step(timeout: &str) -> String {
    format!("  - id: s\n    bin: jq\n    args: [\"-n\", \"1\"]\n    timeout_s: {timeout}\n")
}

#[test]
fn time_budget_is_the_sum_of_the_step_timeouts_plus_the_backstop() {
    let text = contract(&format!("{}{}", step("10"), step("5")), "params: []\n");
    let got = parse_contract(&text).expect("valid contract");
    assert_eq!(got.timeout, run_timeout(&[10, 5]));
    assert_eq!(got.timeout, Duration::from_secs(47));
}

#[test]
fn a_contract_with_params_is_flagged_and_one_without_is_not() {
    let with = contract(&step("10"), "params:\n  - {name: n, type: integer}\n");
    let without = contract(&step("10"), "params: []\n");
    let absent = contract(&step("10"), "");
    assert!(parse_contract(&with).expect("valid").has_params);
    assert!(!parse_contract(&without).expect("valid").has_params);
    assert!(!parse_contract(&absent).expect("valid").has_params);
}

#[test]
fn timeout_bounds_are_one_to_six_hundred_seconds_inclusive() {
    for ok in ["1", "600"] {
        assert!(parse_contract(&contract(&step(ok), "")).is_some(), "{ok}");
    }
    for bad in ["0", "601", "-1", "1.5", "\"10\""] {
        assert!(parse_contract(&contract(&step(bad), "")).is_none(), "{bad}");
    }
}

#[test]
fn a_missing_timeout_is_refused() {
    let text = "schema: gate-contract/v1\nid: g\nmeasure:\n  - id: s\n    bin: jq\n";
    assert_eq!(parse_contract(text), None);
}

#[test]
fn measure_step_count_is_one_to_eight() {
    assert!(parse_contract("schema: gate-contract/v1\nmeasure: []\n").is_none());
    let eight = (0..8).map(|_| step("1")).collect::<String>();
    assert!(parse_contract(&contract(&eight, "")).is_some());
    let nine = (0..9).map(|_| step("1")).collect::<String>();
    assert!(parse_contract(&contract(&nine, "")).is_none());
}

#[test]
fn only_the_gate_contract_v1_schema_is_read() {
    let other = contract(&step("10"), "").replace("gate-contract/v1", "gate-contract/v2");
    assert_eq!(parse_contract(&other), None);
    assert_eq!(parse_contract("measure: [\n"), None);
    assert_eq!(parse_contract(""), None);
}

#[test]
fn a_readable_file_gives_its_contract() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("g.yaml");
    std::fs::write(&path, contract(&step("7"), "")).unwrap();
    let got = read_contract("g", &path).expect("readable");
    assert_eq!(
        got,
        GateContract {
            timeout: run_timeout(&[7]),
            has_params: false,
        }
    );
}

#[test]
fn a_missing_file_is_unmeasured_with_contract_unreadable() {
    let dir = tempfile::tempdir().unwrap();
    let run = read_contract("g", &dir.path().join("absent.yaml")).expect_err("missing");
    assert_eq!(run.verdict.outcome, Outcome::Unmeasured);
    assert_eq!(run.verdict.exit_code(), 2);
    assert_eq!(
        run.verdict.line,
        "GATE g UNMEASURED reason=contract-unreadable step=-"
    );
    assert_eq!(run.reason, Some("contract-unreadable"));
}

#[test]
fn a_malformed_file_is_unmeasured_with_contract_unreadable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("g.yaml");
    std::fs::write(&path, "schema: [unterminated\n").unwrap();
    let run = read_contract("g", &path).expect_err("malformed");
    assert_eq!(run.reason, Some("contract-unreadable"));
    assert_eq!(run.verdict.outcome, Outcome::Unmeasured);
}
