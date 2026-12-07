//! Unit tests for shadow-window verification, policy schema strictness, and serial_violation.

use super::reconcile::{reconcile, verify_shadow_window};
use super::types::{
    BaseState, BotComment, CheckState, PrSnapshot, QueueInput, QueuePolicy, QueueState,
    ShadowLedgerEntry, TrustedPoster,
};

const SHA_1: &str = "1111111111111111111111111111111111111111";
const SHA_2: &str = "2222222222222222222222222222222222222222";

fn ledger_entry(
    ts: u64,
    repo: &str,
    shadow: bool,
    serial_violation: bool,
    faults: Vec<&str>,
) -> ShadowLedgerEntry {
    ShadowLedgerEntry {
        ts_epoch: ts,
        repo: repo.into(),
        shadow,
        base_state: BaseState::Green,
        in_flight_pr: None,
        actions: vec![],
        faults: faults.into_iter().map(String::from).collect(),
        serial_violation,
    }
}

#[test]
fn shadow_check_refuses_empty_short_faulty_violation_non_shadow_and_non_monotonic() {
    // Anti-vacuity: empty ledger fails closed.
    let empty = verify_shadow_window(&[], 7200);
    assert!(!empty.passed);
    assert!(empty.reasons.iter().any(|r| r.contains("empty_ledger")));

    // Short span fails closed.
    let short = verify_shadow_window(
        &[
            ledger_entry(1_000, "acme/widget", true, false, vec![]),
            ledger_entry(8_199, "acme/widget", true, false, vec![]),
        ],
        7200,
    );
    assert!(!short.passed);
    assert_eq!(short.span_secs, 7199);

    // Faulty entry fails closed even when span >= min_secs.
    let faulty = verify_shadow_window(
        &[
            ledger_entry(1_000, "acme/widget", true, false, vec![]),
            ledger_entry(9_000, "acme/widget", true, false, vec!["invalid_policy"]),
        ],
        7200,
    );
    assert!(!faulty.passed);
    assert!(faulty.reasons.iter().any(|r| r.contains("faults_recorded")));

    // Serial violation fails closed.
    let serial = verify_shadow_window(
        &[
            ledger_entry(1_000, "acme/widget", true, true, vec![]),
            ledger_entry(9_000, "acme/widget", true, false, vec![]),
        ],
        7200,
    );
    assert!(!serial.passed);
    assert!(serial
        .reasons
        .iter()
        .any(|r| r.contains("serial_violation")));

    // Non-shadow entry fails closed.
    let non_shadow = verify_shadow_window(
        &[
            ledger_entry(1_000, "acme/widget", false, false, vec![]),
            ledger_entry(9_000, "acme/widget", true, false, vec![]),
        ],
        7200,
    );
    assert!(!non_shadow.passed);
    assert!(non_shadow
        .reasons
        .iter()
        .any(|r| r.contains("non_shadow_entry")));

    // Non-monotonic timestamps fail closed even when max_ts - min_ts >= min_secs.
    let non_monotonic = verify_shadow_window(
        &[
            ledger_entry(1_000, "acme/widget", true, false, vec![]),
            ledger_entry(5_000, "acme/widget", true, false, vec![]),
            ledger_entry(4_999, "acme/widget", true, false, vec![]),
            ledger_entry(8_200, "acme/widget", true, false, vec![]),
        ],
        7200,
    );
    assert!(!non_monotonic.passed);
    assert!(non_monotonic
        .reasons
        .iter()
        .any(|r| r.contains("non_monotonic_timestamp")));

    // Exact boundary span with clean shadow entries passes.
    let ok = verify_shadow_window(
        &[
            ledger_entry(1_000, "acme/widget", true, false, vec![]),
            ledger_entry(8_200, "acme/widget", true, false, vec![]),
        ],
        7200,
    );
    assert!(ok.passed);
    assert_eq!(ok.span_secs, 7200);
    assert!(ok.reasons.is_empty());
}

#[test]
fn shadow_check_refuses_mixed_repo_and_empty_repo_ledgers() {
    let mixed = verify_shadow_window(
        &[
            ledger_entry(1_000, "acme/widget", true, false, vec![]),
            ledger_entry(8_200, "acme/other", true, false, vec![]),
        ],
        7200,
    );
    assert!(!mixed.passed);
    assert!(mixed.reasons.iter().any(|r| r.contains("mixed_repo")));

    let empty_repo = verify_shadow_window(
        &[
            ledger_entry(1_000, "", true, false, vec![]),
            ledger_entry(8_200, "", true, false, vec![]),
        ],
        7200,
    );
    assert!(!empty_repo.passed);
    assert!(empty_repo.reasons.iter().any(|r| r.contains("empty_repo")));
}

#[test]
fn serde_denies_unknown_fields_in_policy_and_inputs() {
    let bad_policy = "max_in_flight: 1\nmax_batch: 1\nshadow: true\nunknown_typo_key: 42\n";
    let err = serde_yaml_ng::from_str::<QueuePolicy>(bad_policy)
        .expect_err("unknown field in QueuePolicy YAML must fail");
    assert!(err.to_string().contains("unknown field"));

    let bad_input = r#"{"state":{"repo":"acme/widget","base_state":"green","now_epoch":1},"prs":[],"extra":true}"#;
    assert!(serde_json::from_str::<QueueInput>(bad_input).is_err());

    let bad_entry = r#"{"ts_epoch":1,"repo":"acme/widget","shadow":true,"base_state":"green","in_flight_pr":null,"actions":[],"extra":1}"#;
    assert!(serde_json::from_str::<ShadowLedgerEntry>(bad_entry).is_err());
}

#[test]
fn serial_violation_fires_when_input_exceeds_max_in_flight_and_blocks_shadow_window() {
    let policy = QueuePolicy {
        max_in_flight: 1,
        max_batch: 1,
        shadow: true,
        trusted_posters: vec![TrustedPoster {
            login: "review-bot-a".into(),
            id: 1001,
            is_bot: true,
        }],
        require_neon_on_gate_path: true,
    };
    let state = QueueState {
        repo: "acme/widget".into(),
        base_state: BaseState::Green,
        in_flight_pr: None,
        now_epoch: 5_000,
    };
    let make_armed = |num: u64, sha: &str, created: u64| PrSnapshot {
        number: num,
        head_sha: sha.into(),
        base_ref: "main".into(),
        draft: false,
        mergeable: true,
        behind_base: false,
        checks: CheckState::Green,
        armed: true,
        gate_path: false,
        authoring_lanes: vec!["author-lane".into()],
        comments: vec![BotComment {
            author_login: "review-bot-a".into(),
            author_id: 1001,
            is_bot: true,
            created_at_epoch: created + 10,
            body: format!("LANE: review-a\nHEAD: {sha}\nVERDICT: PASS\n"),
        }],
        hold: false,
        main_red_fix: false,
        created_at_epoch: created,
    };

    let plan = reconcile(
        &policy,
        &state,
        &[make_armed(10, SHA_1, 100), make_armed(11, SHA_2, 200)],
    );
    assert!(
        plan.serial_violation,
        "2 armed PRs with max_in_flight=1 must record serial_violation"
    );

    let check = verify_shadow_window(
        &[
            ledger_entry(1_000, "acme/widget", true, false, vec![]),
            plan.to_ledger_entry(9_000),
        ],
        7200,
    );
    assert!(!check.passed);
    assert!(check.reasons.iter().any(|r| r.contains("serial_violation")));
}
