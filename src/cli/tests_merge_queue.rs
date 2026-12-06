//! Unit tests for `src/cli/merge_queue.rs` (I/O, JSONL, error paths).

use super::merge_queue::{
    append_ledger_entry, load_policy, read_ledger_entries, run_reconcile, run_shadow_check,
};
use crate::core::merge_queue::{
    BaseState, BotComment, CheckState, PrSnapshot, QueueInput, QueueState, ShadowLedgerEntry,
};
use std::io::Cursor;

const SHA_1: &str = "1111111111111111111111111111111111111111";

fn sample_policy_yaml() -> &'static str {
    "max_in_flight: 1\nmax_batch: 1\nshadow: true\nrequire_neon_on_gate_path: true\ntrusted_posters:\n  - login: review-bot-a\n    id: 1001\n    is_bot: true\n"
}

fn sample_input(now_epoch: u64) -> QueueInput {
    QueueInput {
        state: QueueState {
            repo: "acme/widget".into(),
            base_state: BaseState::Green,
            in_flight_pr: None,
            now_epoch,
        },
        prs: vec![PrSnapshot {
            number: 10,
            head_sha: SHA_1.into(),
            base_ref: "main".into(),
            draft: false,
            mergeable: true,
            behind_base: false,
            checks: CheckState::Green,
            armed: false,
            gate_path: false,
            authoring_lanes: vec!["author-lane".into()],
            comments: vec![BotComment {
                author_login: "review-bot-a".into(),
                author_id: 1001,
                is_bot: true,
                created_at_epoch: now_epoch - 5,
                body: format!("LANE: review-a\nHEAD: {SHA_1}\nVERDICT: PASS\n"),
            }],
            hold: false,
            main_red_fix: false,
            created_at_epoch: 1_000,
        }],
    }
}

#[test]
fn reconcile_writes_plan_appends_ledger_and_shadow_check_passes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let policy_path = dir.path().join("policy.yaml");
    let ledger_path = dir.path().join("nested").join("ledger.jsonl");
    std::fs::write(&policy_path, sample_policy_yaml()).expect("write policy");

    for ts in [1_000u64, 8_200u64] {
        let json_in = serde_json::to_string(&sample_input(ts)).expect("json");
        let mut reader = Cursor::new(json_in.as_bytes());
        let mut out = Vec::new();
        run_reconcile(
            &policy_path,
            Some(&ledger_path),
            true,
            &mut reader,
            &mut out,
        )
        .expect("reconcile ok");
        let stdout = String::from_utf8(out).expect("utf8");
        assert!(stdout.contains("\"shadow\": true"));
        assert!(stdout.contains("\"action\": \"arm\""));
    }

    let entries = read_ledger_entries(&ledger_path).expect("read ledger");
    assert_eq!(entries.len(), 2);

    let mut check_out = Vec::new();
    run_shadow_check(&ledger_path, 7200, &mut check_out).expect("shadow check pass");
    let check_json = String::from_utf8(check_out).expect("utf8");
    assert!(check_json.contains("\"passed\": true"));
}

#[test]
fn reconcile_apply_flag_and_invalid_policy_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let policy_path = dir.path().join("policy.yaml");
    std::fs::write(&policy_path, sample_policy_yaml()).expect("write policy");

    let json_in = serde_json::to_string(&sample_input(1_000)).expect("json");
    let mut out = Vec::new();
    run_reconcile(
        &policy_path,
        None,
        false,
        &mut Cursor::new(json_in.as_bytes()),
        &mut out,
    )
    .expect("apply plan ok");
    assert!(String::from_utf8(out)
        .expect("utf8")
        .contains("\"shadow\": false"));

    // Invalid policy (max_batch: 9) records fault and exits Err.
    let bad_policy = dir.path().join("bad.yaml");
    let bad_ledger = dir.path().join("bad.jsonl");
    std::fs::write(&bad_policy, "max_in_flight: 1\nmax_batch: 9\n").expect("write bad");
    let mut out_err = Vec::new();
    let err = run_reconcile(
        &bad_policy,
        Some(&bad_ledger),
        true,
        &mut Cursor::new(json_in.as_bytes()),
        &mut out_err,
    )
    .expect_err("invalid policy must fail");
    assert!(err.contains("max_batch"));
}

#[test]
fn io_and_parse_errors_fail_closed() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(load_policy(&dir.path().join("missing.yaml")).is_err());

    let bad_yaml = dir.path().join("invalid.yaml");
    std::fs::write(&bad_yaml, "max_in_flight: [unclosed").expect("write");
    assert!(load_policy(&bad_yaml).is_err());

    let policy_path = dir.path().join("policy.yaml");
    std::fs::write(&policy_path, sample_policy_yaml()).expect("write");
    let mut out = Vec::new();
    assert!(run_reconcile(
        &policy_path,
        None,
        true,
        &mut Cursor::new(b"{not-json"),
        &mut out
    )
    .is_err());

    let bad_ledger = dir.path().join("corrupt.jsonl");
    std::fs::write(&bad_ledger, "\n{not-json}\n").expect("write");
    assert!(read_ledger_entries(&bad_ledger).is_err());
    assert!(read_ledger_entries(&dir.path().join("no-such.jsonl")).is_err());

    // Short ledger fails shadow-check.
    let short_ledger = dir.path().join("short.jsonl");
    let entry = ShadowLedgerEntry {
        ts_epoch: 100,
        repo: "acme/widget".into(),
        shadow: true,
        base_state: BaseState::Green,
        in_flight_pr: None,
        actions: vec![],
        faults: vec![],
        serial_violation: false,
    };
    append_ledger_entry(&short_ledger, &entry).expect("append");
    let mut check_out = Vec::new();
    let err = run_shadow_check(&short_ledger, 7200, &mut check_out).expect_err("short fails");
    assert!(err.contains("insufficient_window"));
}
