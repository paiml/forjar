//! End-to-end CLI tests for `forjar merge-queue` spawning `CARGO_BIN_EXE_forjar`.

use std::io::Write;
use std::process::{Command, Stdio};

const SHA_1: &str = "1111111111111111111111111111111111111111";
const SHA_2: &str = "2222222222222222222222222222222222222222";

fn forjar_bin() -> &'static str {
    env!("CARGO_BIN_EXE_forjar")
}

fn policy_yaml() -> &'static str {
    r#"max_in_flight: 1
max_batch: 1
shadow: true
require_neon_on_gate_path: true
trusted_posters:
  - login: review-bot-a
    id: 1001
    is_bot: true
  - login: neon-bot
    id: 1002
    is_bot: true
"#
}

fn queue_input_json(now_epoch: u64) -> String {
    format!(
        r#"{{
  "state": {{
    "repo": "acme/widget",
    "base_state": "green",
    "in_flight_pr": null,
    "now_epoch": {now_epoch}
  }},
  "prs": [
    {{
      "number": 10,
      "head_sha": "{SHA_1}",
      "base_ref": "main",
      "draft": false,
      "mergeable": true,
      "behind_base": false,
      "checks": "green",
      "armed": false,
      "gate_path": false,
      "authoring_lanes": ["author-lane"],
      "comments": [
        {{
          "author_login": "review-bot-a",
          "author_id": 1001,
          "is_bot": true,
          "created_at_epoch": 900,
          "body": "LANE: review-a\nHEAD: {SHA_1}\nVERDICT: PASS\n"
        }}
      ],
      "hold": false,
      "main_red_fix": false,
      "created_at_epoch": 800
    }},
    {{
      "number": 11,
      "head_sha": "{SHA_2}",
      "base_ref": "main",
      "draft": false,
      "mergeable": true,
      "behind_base": false,
      "checks": "green",
      "armed": false,
      "gate_path": false,
      "authoring_lanes": ["author-lane"],
      "comments": [
        {{
          "author_login": "review-bot-a",
          "author_id": 1001,
          "is_bot": true,
          "created_at_epoch": 910,
          "body": "LANE: review-a\nHEAD: {SHA_2}\nVERDICT: PASS\n"
        }}
      ],
      "hold": false,
      "main_red_fix": false,
      "created_at_epoch": 850
    }}
  ]
}}"#
    )
}

#[test]
fn cli_reconcile_defaults_to_shadow_and_shadow_check_verifies_window() {
    let dir = tempfile::tempdir().expect("tempdir");
    let policy = dir.path().join("policy.yaml");
    let ledger = dir.path().join("shadow.jsonl");
    std::fs::write(&policy, policy_yaml()).expect("write policy");

    for ts in [1_000u64, 8_200u64] {
        let mut child = Command::new(forjar_bin())
            .args([
                "merge-queue",
                "reconcile",
                "--policy",
                policy.to_str().expect("utf8"),
                "--ledger",
                ledger.to_str().expect("utf8"),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn forjar");
        child
            .stdin
            .as_mut()
            .expect("stdin")
            .write_all(queue_input_json(ts).as_bytes())
            .expect("write stdin");
        let output = child.wait_with_output().expect("wait");
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let plan: serde_json::Value =
            serde_json::from_slice(&output.stdout).expect("valid plan json");
        assert_eq!(plan["shadow"], true);
        assert_eq!(plan["in_flight_pr"], 10);
        assert_eq!(plan["actions"][0]["action"], "arm");
        assert_eq!(plan["actions"][1]["action"], "wait_in_flight");
    }

    // Default --min-secs (7200) must PASS on [1000, 8200].
    let ok = Command::new(forjar_bin())
        .args([
            "merge-queue",
            "shadow-check",
            "--ledger",
            ledger.to_str().expect("utf8"),
        ])
        .output()
        .expect("shadow-check");
    assert!(
        ok.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let result: serde_json::Value =
        serde_json::from_slice(&ok.stdout).expect("valid shadow-check json");
    assert_eq!(result["passed"], true);
    assert_eq!(result["span_secs"], 7200);

    // Tighter --min-secs 7201 must FAIL with non-zero exit code.
    let fail = Command::new(forjar_bin())
        .args([
            "merge-queue",
            "shadow-check",
            "--ledger",
            ledger.to_str().expect("utf8"),
            "--min-secs",
            "7201",
        ])
        .output()
        .expect("shadow-check");
    assert!(!fail.status.success());
    let stderr = String::from_utf8_lossy(&fail.stderr);
    assert!(stderr.contains("insufficient_window"), "stderr: {stderr}");
}

#[test]
fn cli_reconcile_apply_flag_sets_shadow_false_and_rejects_shadow_check() {
    let dir = tempfile::tempdir().expect("tempdir");
    let policy = dir.path().join("policy.yaml");
    let ledger = dir.path().join("apply.jsonl");
    std::fs::write(&policy, policy_yaml()).expect("write policy");

    let mut child = Command::new(forjar_bin())
        .args([
            "merge-queue",
            "reconcile",
            "--policy",
            policy.to_str().expect("utf8"),
            "--ledger",
            ledger.to_str().expect("utf8"),
            "--apply",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn forjar");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(queue_input_json(1_000).as_bytes())
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait");
    assert!(output.status.success());
    let plan: serde_json::Value = serde_json::from_slice(&output.stdout).expect("plan json");
    assert_eq!(plan["shadow"], false);

    // Shadow check must reject a ledger containing shadow=false entries.
    let fail = Command::new(forjar_bin())
        .args([
            "merge-queue",
            "shadow-check",
            "--ledger",
            ledger.to_str().expect("utf8"),
            "--min-secs",
            "0",
        ])
        .output()
        .expect("shadow-check");
    assert!(!fail.status.success());
    let stderr = String::from_utf8_lossy(&fail.stderr);
    assert!(stderr.contains("non_shadow_entry"), "stderr: {stderr}");
}

#[test]
fn cli_shadow_check_rejects_empty_ledger() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ledger = dir.path().join("empty.jsonl");
    std::fs::write(&ledger, "").expect("write empty");

    let fail = Command::new(forjar_bin())
        .args([
            "merge-queue",
            "shadow-check",
            "--ledger",
            ledger.to_str().expect("utf8"),
            "--min-secs",
            "0",
        ])
        .output()
        .expect("shadow-check");
    assert!(!fail.status.success());
    assert!(String::from_utf8_lossy(&fail.stderr).contains("empty_ledger"));
}
