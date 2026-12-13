//! `forjar gate comply` end to end: exit codes and printed lines (forjar#2065).

use std::path::Path;
use std::process::Command;

const OK_GATE: &str = "g1: {type: gate, contract: c.yaml, script: s.sh}";
const NO_CONTRACT: &str = "g2: {type: gate, script: s.sh}";
const LIST_CONTRACT: &str = "g2: {type: gate, contract: [a.yaml, b.yaml], script: s.sh}";
const NUMBER_CONTRACT: &str = "g2: {type: gate, contract: 7, script: s.sh}";

fn run(file: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_forjar"))
        .args(["gate", "comply", "-f"])
        .arg(file)
        .args(args)
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (o.status.code(), text(&o.stdout), text(&o.stderr))
}

/// `run` on a fresh dir holding `forjar.yaml` with `resources` and the contract OK_GATE names.
fn comply(resources: &str, args: &[&str]) -> (Option<i32>, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("forjar.yaml");
    let yaml = format!("version: '1.0'\nname: t\nresources: {{{resources}}}\n");
    std::fs::write(&file, yaml).unwrap();
    std::fs::write(dir.path().join("c.yaml"), "x: 1\n").unwrap();
    run(&file, args)
}

#[test]
fn each_c1_shape_prints_its_row_and_exit_code() {
    let cases = [
        (
            OK_GATE,
            "g1",
            2,
            "GATE g1 C2 NOT MEASURED no fresh-generation source",
        ),
        (NO_CONTRACT, "g2", 1, "C1 FAIL no contract;"),
        (LIST_CONTRACT, "g2", 1, "C1 FAIL contract is a list"),
        (NUMBER_CONTRACT, "g2", 1, "C1 FAIL contract must"),
    ];
    for (resource, gate, code, line) in cases {
        let (status, out, _) = comply(resource, &[gate]);
        assert_eq!(status, Some(code), "{resource}");
        assert!(out.contains(line), "{out}");
    }
}

#[test]
fn all_prints_one_row_per_gate_in_file_order() {
    let (status, out, _) = comply(&format!("{OK_GATE}, {LIST_CONTRACT}"), &["--all"]);
    assert!(status == Some(1) && out.lines().count() == 4, "{out}");
    assert!(
        out.starts_with("GATE g1 C1 PASS\nGATE g1 C2 NOT MEASURED"),
        "{out}"
    );
}

#[test]
fn json_is_an_array_with_null_reason_on_pass() {
    let (status, out, _) = comply(&format!("{OK_GATE}, {NO_CONTRACT}"), &["--all", "--json"]);
    assert_eq!(status, Some(1));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v[0]["reason"], serde_json::Value::Null);
    assert_eq!(v[1]["rule"], "C2");
    assert_eq!(v[1]["result"], "not_measured");
    assert!(v[2]["reason"].as_str().unwrap().starts_with("no contract;"));
}

#[test]
fn a_passing_gate_is_never_a_pass_because_c2_is_unmeasured() {
    let (status, out, _) = comply(OK_GATE, &["g1"]);
    assert_eq!(status, Some(2), "{out}");
    assert!(!out.contains("C2 PASS"), "{out}");
}

#[test]
fn a_run_that_evaluates_nothing_exits_2_and_says_why() {
    let pkg = "p: {type: package, packages: [curl]}";
    let cases: [(&str, &[&str], &str); 3] = [
        (OK_GATE, &[], "name a gate or pass --all"),
        (OK_GATE, &["nope"], "no gate named 'nope'"),
        (pkg, &["--all"], "no gates to evaluate"),
    ];
    for (resource, args, reason) in cases {
        let (status, _, err) = comply(resource, args);
        assert_eq!(status, Some(2), "{args:?}");
        assert!(err.contains(reason), "{err}");
    }
}

#[test]
fn an_unreadable_config_exits_2() {
    let dir = tempfile::tempdir().unwrap();
    let (status, _, _) = run(&dir.path().join("absent.yaml"), &["g1"]);
    assert_eq!(status, Some(2));
}

#[test]
fn a_gate_id_with_all_is_refused_by_the_argument_parser() {
    let (status, _, err) = comply(OK_GATE, &["g1", "--all"]);
    assert_ne!(status, Some(0));
    assert!(err.contains("cannot be used with"), "{err}");
}
