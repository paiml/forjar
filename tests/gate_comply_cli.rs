//! `forjar gate comply` end to end: exit codes and printed lines (forjar#2065).

use std::process::{Command, Output};

const OK_GATE: &str = "g1: {type: gate, contract: c.yaml, script: s.sh}";
const NO_CONTRACT: &str = "g2: {type: gate, script: s.sh}";

/// Run `forjar gate comply <args>` against a config whose `resources` is `resources`.
fn comply(resources: &str, args: &[&str]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("forjar.yaml");
    std::fs::write(
        &file,
        format!("version: '1.0'\nname: t\nresources: {{{resources}}}\n"),
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_forjar"))
        .args(["gate", "comply", "-f"])
        .arg(&file)
        .args(args)
        .output()
        .unwrap()
}

fn code(out: &Output) -> i32 {
    out.status.code().unwrap()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn one_gate_with_one_contract_path_exits_0_and_prints_pass() {
    let out = comply(OK_GATE, &["g1"]);
    assert_eq!(code(&out), 0);
    assert_eq!(stdout(&out).trim_end(), "GATE g1 C1 PASS");
}

#[test]
fn a_gate_with_no_contract_exits_1_and_prints_the_reason() {
    let out = comply(NO_CONTRACT, &["g2"]);
    assert_eq!(code(&out), 1);
    assert_eq!(
        stdout(&out).trim_end(),
        "GATE g2 C1 FAIL no contract; name exactly one contract file"
    );
}

#[test]
fn all_over_two_gates_one_failing_prints_one_line_per_gate_and_exits_1() {
    let out = comply(&format!("{OK_GATE}, {NO_CONTRACT}"), &["--all"]);
    assert_eq!(code(&out), 1);
    let text = stdout(&out);
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(text.contains("GATE g1 C1 PASS") && text.contains("GATE g2 C1 FAIL"));
}

#[test]
fn all_on_a_repo_with_no_gates_exits_2_not_0() {
    let out = comply("p: {type: package, packages: [curl]}", &["--all"]);
    assert_eq!(code(&out), 2);
    assert!(String::from_utf8_lossy(&out.stderr).contains("no gates"));
}

#[test]
fn an_unknown_gate_exits_2_and_stderr_names_it() {
    let out = comply(OK_GATE, &["nope"]);
    assert_eq!(code(&out), 2);
    assert!(String::from_utf8_lossy(&out.stderr).contains("nope"));
}

#[test]
fn json_is_an_array_whose_elements_all_carry_the_four_keys() {
    let out = comply(&format!("{OK_GATE}, {NO_CONTRACT}"), &["--all", "--json"]);
    assert_eq!(code(&out), 1);
    let v: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    let items = v.as_array().expect("array");
    assert_eq!(items.len(), 2);
    for item in items {
        for key in ["gate", "rule", "result", "reason"] {
            assert!(item.get(key).is_some(), "{item} lacks {key}");
        }
    }
    assert_eq!(items[1]["result"], "fail");
}

#[test]
fn a_gate_id_with_all_is_refused_by_the_argument_parser() {
    let out = comply(OK_GATE, &["g1", "--all"]);
    assert_ne!(code(&out), 0);
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot be used with"));
}
