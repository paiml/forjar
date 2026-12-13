//! `forjar gate score` end to end: a score never blocks, so a score exits 0 (forjar#1902).

use std::path::Path;
use std::process::Command;

const OK_GATE: &str = "g1: {type: gate, contract: c.yaml, script: s.sh}";

fn run(file: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_forjar"))
        .args(["gate", "score", "-f"])
        .arg(file)
        .args(args)
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (o.status.code(), text(&o.stdout), text(&o.stderr))
}

/// `run` on a fresh dir holding `forjar.yaml` with `resources`.
fn score(resources: &str, args: &[&str]) -> (Option<i32>, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("forjar.yaml");
    let yaml = format!("version: '1.0'\nname: t\nresources: {{{resources}}}\n");
    std::fs::write(&file, yaml).unwrap();
    run(&file, args)
}

#[test]
fn score_cli_a_gate_scoring_zero_still_exits_0() {
    // No input source is wired yet, so every input is unmeasured and the score is 0.
    let (status, out, err) = score(OK_GATE, &["g1"]);
    assert_eq!(status, Some(0), "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["score"], 0);
}

#[test]
fn score_cli_json_names_every_input_with_its_weight_and_measured_flag() {
    let (status, out, err) = score(OK_GATE, &["g1"]);
    assert_eq!(status, Some(0), "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["gate"], "g1");
    let inputs = v["inputs"].as_array().unwrap();
    let weights: Vec<u64> = inputs
        .iter()
        .map(|r| r["weight"].as_u64().unwrap())
        .collect();
    assert_eq!(weights, [45, 20, 15, 10, 10]);
    assert!(inputs
        .iter()
        .all(|r| r["measured"] == false && r["value"] == 0));
    assert_eq!(v["not_measured"].as_array().unwrap().len(), 5);
}

#[test]
fn score_cli_a_run_without_a_gate_or_with_an_unknown_gate_is_an_error() {
    let cases: [(&str, &[&str], &str); 2] = [
        (OK_GATE, &[], "name a gate to score"),
        (OK_GATE, &["nope"], "no gate named 'nope'"),
    ];
    for (resource, args, reason) in cases {
        let (status, _, err) = score(resource, args);
        assert_ne!(status, Some(0), "{args:?}");
        assert!(err.contains(reason), "{err}");
    }
}
