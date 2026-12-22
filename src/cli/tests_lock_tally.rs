//! Pins `tally_machines`, the valid/invalid split printed by `lock validate`
//! and `lock integrity`. Declared from `lock_core.rs`, so it reaches the private fn.

use super::tally_machines;

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn issue(machine: &str, msg: &str) -> (String, String) {
    (machine.to_string(), msg.to_string())
}

#[test]
fn no_issues_leaves_every_machine_valid() {
    assert_eq!(tally_machines(&names(&["a", "b", "c"]), &[]), (3, 0));
    assert_eq!(tally_machines(&names(&["solo"]), &[]), (1, 0));
}

#[test]
fn issues_on_one_machine_count_that_machine_once() {
    let machines = names(&["alpha", "beta", "gamma"]);
    let issues = [
        issue("alpha", "sidecar missing"),
        issue("alpha", "parse error"),
    ];
    assert_eq!(tally_machines(&machines, &issues), (2, 1));
}

#[test]
fn each_flagged_machine_is_invalid_and_the_rest_are_valid() {
    let machines = names(&["m1", "m2", "m3", "m4", "m5"]);
    let issues = [issue("m2", "x"), issue("m4", "y"), issue("m4", "z")];
    assert_eq!(tally_machines(&machines, &issues), (3, 2));
    let machines = names(&["n1", "n2"]);
    let issues = [issue("n1", "x")];
    assert_eq!(tally_machines(&machines, &issues), (1, 1));
}

#[test]
fn one_machine_flips_exactly_at_its_first_issue() {
    assert_eq!(tally_machines(&names(&["solo"]), &[]), (1, 0));
    assert_eq!(
        tally_machines(&names(&["solo"]), &[issue("solo", "x")]),
        (0, 1)
    );
}
