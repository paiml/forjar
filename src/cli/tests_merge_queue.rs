//! Unit tests for `src/cli/merge_queue.rs` (I/O, JSONL, error paths).

use super::merge_queue::{
    append_ledger_entry, load_policy, read_ledger_entries, run_reconcile, run_shadow_check,
};
use crate::core::error::ErrorClass;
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
                created_at_epoch: now_epoch.saturating_sub(5),
                body: format!("LANE: review-a\nHEAD: {SHA_1}\nVERDICT: PASS\n"),
            }],
            hold: false,
            main_red_fix: false,
            created_at_epoch: 1_000,
        }],
    }
}

#[test]
fn reconcile_stamps_wall_clock_and_rejects_forged_stdin_window() {
    let dir = tempfile::tempdir().expect("tempdir");
    let policy_path = dir.path().join("policy.yaml");
    let ledger_path = dir.path().join("nested").join("ledger.jsonl");
    std::fs::write(&policy_path, sample_policy_yaml()).expect("write policy");

    // Supplying forged stdin timestamps (0 and 7200) must NOT forge a 7200s ledger span.
    for forged_ts in [0u64, 7_200u64] {
        let json_in = serde_json::to_string(&sample_input(forged_ts)).expect("json");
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
    assert!(entries[0].ts_epoch > 1_000_000_000);
    assert!(entries[1].ts_epoch >= entries[0].ts_epoch);

    let mut check_fail = Vec::new();
    let err =
        run_shadow_check(&ledger_path, 7200, &mut check_fail).expect_err("forged span must fail");
    assert!(err.message().contains("insufficient_window"));

    let mut check_zero = Vec::new();
    run_shadow_check(&ledger_path, 0, &mut check_zero).expect("zero min_secs passes");
    assert!(String::from_utf8(check_zero)
        .expect("utf8")
        .contains("\"passed\": true"));

    // A genuine monotonic ledger spanning 7200s passes shadow-check.
    let soak_ledger = dir.path().join("soak.jsonl");
    for ts in [1_000u64, 8_200u64] {
        append_ledger_entry(
            &soak_ledger,
            &ShadowLedgerEntry {
                ts_epoch: ts,
                repo: "acme/widget".into(),
                shadow: true,
                base_state: BaseState::Green,
                in_flight_pr: None,
                actions: vec![],
                faults: vec![],
                serial_violation: false,
            },
        )
        .expect("append");
    }
    let mut check_soak = Vec::new();
    run_shadow_check(&soak_ledger, 7200, &mut check_soak).expect("7200s soak passes");
    assert!(String::from_utf8(check_soak)
        .expect("utf8")
        .contains("\"passed\": true"));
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
    assert!(err.message().contains("max_batch"));
}

#[test]
fn io_and_parse_errors_fail_closed() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(load_policy(&dir.path().join("missing.yaml")).is_err());

    let bad_yaml = dir.path().join("invalid.yaml");
    std::fs::write(&bad_yaml, "max_in_flight: [unclosed").expect("write");
    let bad = load_policy(&bad_yaml).expect_err("malformed policy");
    assert_eq!(bad.class(), ErrorClass::Validation);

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
    assert!(err.message().contains("insufficient_window"));
}
