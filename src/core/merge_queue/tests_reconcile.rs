//! Unit tests for the pure serial merge-queue reconciler and shadow verifier.

use super::reconcile::{reconcile, verify_shadow_window};
use super::types::{
    BaseState, BotComment, CheckState, PrSnapshot, QueuePolicy, QueueState, ReconcileAction,
    ShadowLedgerEntry, TrustedPoster,
};

const SHA_1: &str = "1111111111111111111111111111111111111111";
const SHA_2: &str = "2222222222222222222222222222222222222222";
const SHA_3: &str = "3333333333333333333333333333333333333333";

fn default_policy() -> QueuePolicy {
    QueuePolicy {
        max_in_flight: 1,
        max_batch: 1,
        shadow: true,
        trusted_posters: vec![
            TrustedPoster {
                login: "review-bot-a".into(),
                id: 1001,
                is_bot: true,
            },
            TrustedPoster {
                login: "neon-bot".into(),
                id: 1002,
                is_bot: true,
            },
        ],
        require_neon_on_gate_path: true,
    }
}

fn green_state() -> QueueState {
    QueueState {
        repo: "acme/widget".into(),
        base_state: BaseState::Green,
        in_flight_pr: None,
        now_epoch: 10_000,
    }
}

fn pass_comment(sha: &str, lane: &str, ts: u64) -> BotComment {
    let (login, id) = if lane.starts_with("neon") {
        ("neon-bot", 1002)
    } else {
        ("review-bot-a", 1001)
    };
    BotComment {
        author_login: login.into(),
        author_id: id,
        is_bot: true,
        created_at_epoch: ts,
        body: format!("LANE: {lane}\nHEAD: {sha}\nVERDICT: PASS\n"),
    }
}

fn eligible_pr(number: u64, sha: &str, created: u64) -> PrSnapshot {
    PrSnapshot {
        number,
        head_sha: sha.into(),
        base_ref: "main".into(),
        draft: false,
        mergeable: true,
        behind_base: false,
        checks: CheckState::Green,
        armed: false,
        gate_path: false,
        authoring_lanes: vec!["author-lane".into()],
        comments: vec![pass_comment(sha, "review-a", created + 10)],
        hold: false,
        main_red_fix: false,
        created_at_epoch: created,
    }
}

#[test]
fn invalid_policy_fails_closed() {
    let mut bad_flight = default_policy();
    bad_flight.max_in_flight = 0;
    let plan = reconcile(&bad_flight, &green_state(), &[eligible_pr(1, SHA_1, 100)]);
    assert!(plan.actions.is_empty());
    assert!(!plan.faults.is_empty());

    let mut bad_batch_zero = default_policy();
    bad_batch_zero.max_batch = 0;
    let plan_zero = reconcile(
        &bad_batch_zero,
        &green_state(),
        &[eligible_pr(1, SHA_1, 100)],
    );
    assert!(plan_zero.actions.is_empty());
    assert!(!plan_zero.faults.is_empty());

    let mut bad_batch_high = default_policy();
    bad_batch_high.max_batch = 5;
    let plan_high = reconcile(
        &bad_batch_high,
        &green_state(),
        &[eligible_pr(1, SHA_1, 100)],
    );
    assert!(plan_high.actions.is_empty());
    assert!(!plan_high.faults.is_empty());
}

#[test]
fn serial_cap_arms_oldest_only_never_mass_arms() {
    let policy = default_policy();
    // Deliberately unsorted input; tie-break by lowest PR number on equal timestamp.
    let prs = vec![
        eligible_pr(12, SHA_3, 200),
        eligible_pr(11, SHA_2, 100),
        eligible_pr(10, SHA_1, 100),
    ];
    let plan = reconcile(&policy, &green_state(), &prs);
    assert!(plan.faults.is_empty());
    assert!(!plan.serial_violation);
    assert_eq!(plan.in_flight_pr, Some(10));
    assert_eq!(
        plan.actions,
        vec![
            ReconcileAction::Arm {
                pr: 10,
                expected_head_sha: SHA_1.into(),
                reason: "eligible_serial_head".into(),
            },
            ReconcileAction::WaitInFlight {
                pr: 11,
                blocking_pr: 10,
            },
            ReconcileAction::WaitInFlight {
                pr: 12,
                blocking_pr: 10,
            },
        ]
    );
}

#[test]
fn already_armed_pr_blocks_others_with_wait_in_flight() {
    let policy = default_policy();
    let mut pr1 = eligible_pr(10, SHA_1, 100);
    pr1.armed = true;
    let pr2 = eligible_pr(11, SHA_2, 50);
    let plan = reconcile(&policy, &green_state(), &[pr2, pr1]);
    assert_eq!(plan.in_flight_pr, Some(10));
    assert_eq!(
        plan.actions,
        vec![
            ReconcileAction::Noop {
                pr: 10,
                reason: "already_armed".into(),
            },
            ReconcileAction::WaitInFlight {
                pr: 11,
                blocking_pr: 10,
            },
        ]
    );
}

#[test]
fn open_in_flight_pr_blocks_other_prs() {
    let policy = default_policy();
    let mut state = green_state();
    state.in_flight_pr = Some(20);
    let mut pr20 = eligible_pr(20, SHA_1, 200);
    pr20.checks = CheckState::Pending;
    let pr10 = eligible_pr(10, SHA_2, 100);
    let plan = reconcile(&policy, &state, &[pr10, pr20]);
    assert_eq!(plan.in_flight_pr, Some(20));
    assert_eq!(
        plan.actions,
        vec![
            ReconcileAction::Noop {
                pr: 20,
                reason: "checks_pending".into(),
            },
            ReconcileAction::WaitInFlight {
                pr: 10,
                blocking_pr: 20,
            },
        ]
    );
}

#[test]
fn behind_base_emits_update_branch_before_arm() {
    let policy = default_policy();
    let mut pr1 = eligible_pr(10, SHA_1, 100);
    pr1.behind_base = true;
    let pr2 = eligible_pr(11, SHA_2, 200);
    let plan = reconcile(&policy, &green_state(), &[pr1, pr2]);
    assert_eq!(plan.in_flight_pr, Some(10));
    assert_eq!(
        plan.actions,
        vec![
            ReconcileAction::UpdateBranch {
                pr: 10,
                expected_head_sha: SHA_1.into(),
            },
            ReconcileAction::WaitInFlight {
                pr: 11,
                blocking_pr: 10,
            },
        ]
    );
}

#[test]
fn checks_pending_emits_noop_and_does_not_arm() {
    let policy = default_policy();
    let mut pr = eligible_pr(10, SHA_1, 100);
    pr.checks = CheckState::Pending;
    let plan = reconcile(&policy, &green_state(), &[pr]);
    assert_eq!(
        plan.actions,
        vec![ReconcileAction::Noop {
            pr: 10,
            reason: "checks_pending".into(),
        }]
    );
}

#[test]
fn red_or_unmeasured_base_blocks_non_fix_and_disarms_armed_prs() {
    let policy = default_policy();
    for base_state in [BaseState::Red, BaseState::Unmeasured] {
        let state = QueueState {
            base_state,
            ..green_state()
        };
        let mut armed_regular = eligible_pr(10, SHA_1, 100);
        armed_regular.armed = true;
        let regular_unarmed = eligible_pr(11, SHA_2, 110);
        let mut red_fix = eligible_pr(12, SHA_3, 120);
        red_fix.main_red_fix = true;

        let plan = reconcile(&policy, &state, &[armed_regular, regular_unarmed, red_fix]);
        assert!(plan.actions.contains(&ReconcileAction::Disarm {
            pr: 10,
            reason: "base_not_green".into(),
        }));
        assert!(plan.actions.contains(&ReconcileAction::Hold {
            pr: 11,
            reason: "base_not_green".into(),
        }));
        assert!(plan.actions.contains(&ReconcileAction::Arm {
            pr: 12,
            expected_head_sha: SHA_3.into(),
            reason: "eligible_serial_head".into(),
        }));
    }
}

#[test]
fn ineligible_armed_prs_are_disarmed() {
    let policy = default_policy();
    let mut draft_armed = eligible_pr(1, SHA_1, 100);
    draft_armed.draft = true;
    draft_armed.armed = true;

    let mut hold_armed = eligible_pr(2, SHA_1, 110);
    hold_armed.hold = true;
    hold_armed.armed = true;

    let mut unmergeable_armed = eligible_pr(3, SHA_1, 120);
    unmergeable_armed.mergeable = false;
    unmergeable_armed.armed = true;

    let mut red_checks_armed = eligible_pr(4, SHA_1, 130);
    red_checks_armed.checks = CheckState::Red;
    red_checks_armed.armed = true;

    let mut unmeasured_checks_armed = eligible_pr(5, SHA_1, 140);
    unmeasured_checks_armed.checks = CheckState::Unmeasured;
    unmeasured_checks_armed.armed = true;

    let mut bad_receipts_armed = eligible_pr(6, SHA_1, 150);
    bad_receipts_armed.comments.clear();
    bad_receipts_armed.armed = true;

    let plan = reconcile(
        &policy,
        &green_state(),
        &[
            draft_armed,
            hold_armed,
            unmergeable_armed,
            red_checks_armed,
            unmeasured_checks_armed,
            bad_receipts_armed,
        ],
    );
    assert_eq!(plan.actions.len(), 6);
    assert!(plan
        .actions
        .iter()
        .all(|a| matches!(a, ReconcileAction::Disarm { .. })));
}

#[test]
fn excess_armed_prs_above_serial_cap_are_disarmed() {
    let policy = default_policy();
    let mut pr1 = eligible_pr(10, SHA_1, 100);
    pr1.armed = true;
    let mut pr2 = eligible_pr(11, SHA_2, 200);
    pr2.armed = true;
    let plan = reconcile(&policy, &green_state(), &[pr1, pr2]);
    assert_eq!(plan.in_flight_pr, Some(10));
    assert!(plan.actions.contains(&ReconcileAction::Disarm {
        pr: 11,
        reason: "exceeds_max_in_flight".into(),
    }));
}

fn ledger_entry(
    ts: u64,
    shadow: bool,
    serial_violation: bool,
    faults: Vec<&str>,
) -> ShadowLedgerEntry {
    ShadowLedgerEntry {
        ts_epoch: ts,
        repo: "acme/widget".into(),
        shadow,
        base_state: BaseState::Green,
        in_flight_pr: None,
        actions: vec![],
        faults: faults.into_iter().map(String::from).collect(),
        serial_violation,
    }
}

#[test]
fn shadow_check_refuses_empty_short_faulty_violation_and_non_shadow() {
    // Anti-vacuity: empty ledger fails closed.
    let empty = verify_shadow_window(&[], 7200);
    assert!(!empty.passed);
    assert!(empty.reasons.iter().any(|r| r.contains("empty_ledger")));

    // Short span fails closed.
    let short = verify_shadow_window(
        &[
            ledger_entry(1_000, true, false, vec![]),
            ledger_entry(8_199, true, false, vec![]),
        ],
        7200,
    );
    assert!(!short.passed);
    assert_eq!(short.span_secs, 7199);

    // Faulty entry fails closed even when span >= min_secs.
    let faulty = verify_shadow_window(
        &[
            ledger_entry(1_000, true, false, vec![]),
            ledger_entry(9_000, true, false, vec!["invalid_policy"]),
        ],
        7200,
    );
    assert!(!faulty.passed);
    assert!(faulty.reasons.iter().any(|r| r.contains("faults_recorded")));

    // Serial violation fails closed.
    let serial = verify_shadow_window(
        &[
            ledger_entry(1_000, true, true, vec![]),
            ledger_entry(9_000, true, false, vec![]),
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
            ledger_entry(1_000, false, false, vec![]),
            ledger_entry(9_000, true, false, vec![]),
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
            ledger_entry(1_000, true, false, vec![]),
            ledger_entry(5_000, true, false, vec![]),
            ledger_entry(4_999, true, false, vec![]),
            ledger_entry(8_200, true, false, vec![]),
        ],
        7200,
    );
    assert!(!non_monotonic.passed);
    assert!(non_monotonic
        .reasons
        .iter()
        .any(|r| r.contains("non_monotonic_timestamp")));

    // Exact boundary span with clean shadow entries passes!
    let ok = verify_shadow_window(
        &[
            ledger_entry(1_000, true, false, vec![]),
            ledger_entry(8_200, true, false, vec![]),
        ],
        7200,
    );
    assert!(ok.passed);
    assert_eq!(ok.span_secs, 7200);
    assert!(ok.reasons.is_empty());
}

#[test]
fn unarmed_ineligible_and_in_flight_ready_and_behind_base_paths() {
    let policy = default_policy();
    // Unarmed draft -> Noop("draft"); unarmed hold/unmergeable/checks_red/checks_unmeasured -> Hold.
    let mut draft = eligible_pr(1, SHA_1, 100);
    draft.draft = true;
    let mut hold = eligible_pr(2, SHA_1, 110);
    hold.hold = true;
    let mut unmergeable = eligible_pr(3, SHA_1, 120);
    unmergeable.mergeable = false;
    let mut red = eligible_pr(4, SHA_1, 130);
    red.checks = CheckState::Red;
    let mut unmeasured = eligible_pr(5, SHA_1, 140);
    unmeasured.checks = CheckState::Unmeasured;

    let plan = reconcile(
        &policy,
        &green_state(),
        &[draft, hold, unmergeable, red, unmeasured],
    );
    assert!(plan.actions.contains(&ReconcileAction::Noop {
        pr: 1,
        reason: "draft".into(),
    }));
    assert!(plan.actions.contains(&ReconcileAction::Hold {
        pr: 2,
        reason: "hold".into(),
    }));
    assert!(plan.actions.contains(&ReconcileAction::Hold {
        pr: 3,
        reason: "not_mergeable".into(),
    }));
    assert!(plan.actions.contains(&ReconcileAction::Hold {
        pr: 4,
        reason: "checks_red".into(),
    }));
    assert!(plan.actions.contains(&ReconcileAction::Hold {
        pr: 5,
        reason: "checks_unmeasured".into(),
    }));

    // Open in_flight_pr that is unarmed + Green -> Arm("in_flight_ready");
    // Open in_flight_pr that is behind_base -> UpdateBranch.
    let mut state = green_state();
    state.in_flight_pr = Some(30);
    let pr30_ready = eligible_pr(30, SHA_1, 100);
    let plan_ready = reconcile(&policy, &state, &[pr30_ready]);
    assert_eq!(
        plan_ready.actions,
        vec![ReconcileAction::Arm {
            pr: 30,
            expected_head_sha: SHA_1.into(),
            reason: "in_flight_ready".into(),
        }]
    );

    let mut pr30_behind = eligible_pr(30, SHA_1, 100);
    pr30_behind.behind_base = true;
    let plan_behind = reconcile(&policy, &state, &[pr30_behind]);
    assert_eq!(
        plan_behind.actions,
        vec![ReconcileAction::UpdateBranch {
            pr: 30,
            expected_head_sha: SHA_1.into(),
        }]
    );
}
