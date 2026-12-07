//! Pure serial merge-queue reconciler and shadow-window verifier.
//!
//! Zero I/O: transforms `(QueuePolicy, QueueState, &[PrSnapshot])` into a
//! deterministic [`ReconcilePlan`], and verifies soak windows over
//! `&[ShadowLedgerEntry]`.

use super::receipts::evaluate_receipts;
use super::types::{
    BaseState, CheckState, PrSnapshot, QueuePolicy, QueueState, ReconcileAction, ReconcilePlan,
    ShadowCheckResult, ShadowLedgerEntry,
};
use std::collections::BTreeSet;

fn eligibility_blocker(
    policy: &QueuePolicy,
    state: &QueueState,
    pr: &PrSnapshot,
) -> Option<(String, bool)> {
    if state.base_state != BaseState::Green && !pr.main_red_fix {
        return Some(("base_not_green".to_string(), false));
    }
    if pr.draft {
        return Some(("draft".to_string(), true));
    }
    if pr.hold {
        return Some(("hold".to_string(), false));
    }
    if !pr.mergeable {
        return Some(("not_mergeable".to_string(), false));
    }
    match pr.checks {
        CheckState::Red => return Some(("checks_red".to_string(), false)),
        CheckState::Unmeasured => return Some(("checks_unmeasured".to_string(), false)),
        CheckState::Green | CheckState::Pending => {}
    }
    let eval = evaluate_receipts(policy, pr);
    if !eval.valid {
        let reason = eval
            .reason
            .unwrap_or_else(|| "invalid_receipts".to_string());
        return Some((reason, false));
    }
    None
}

fn push_in_flight_actions(
    pr: &PrSnapshot,
    disarms: &mut Vec<ReconcileAction>,
    slot_actions: &mut Vec<ReconcileAction>,
) {
    if pr.behind_base {
        // TOCTOU guard: disarm auto-merge BEFORE updating branch HEAD so an
        // unreviewed post-update commit can never merge automatically.
        if pr.armed {
            disarms.push(ReconcileAction::Disarm {
                pr: pr.number,
                reason: "behind_base_before_update".to_string(),
            });
        }
        slot_actions.push(ReconcileAction::UpdateBranch {
            pr: pr.number,
            expected_head_sha: pr.head_sha.clone(),
        });
        return;
    }
    if pr.armed {
        slot_actions.push(ReconcileAction::Noop {
            pr: pr.number,
            reason: "already_armed".to_string(),
        });
        return;
    }
    if pr.checks == CheckState::Green {
        slot_actions.push(ReconcileAction::Arm {
            pr: pr.number,
            expected_head_sha: pr.head_sha.clone(),
            reason: "in_flight_ready".to_string(),
        });
        return;
    }
    slot_actions.push(ReconcileAction::Noop {
        pr: pr.number,
        reason: "checks_pending".to_string(),
    });
}

fn action_for_eligible_unarmed(
    pr: &PrSnapshot,
    max_in_flight: usize,
    active_slots: &mut Vec<u64>,
) -> ReconcileAction {
    if active_slots.len() >= max_in_flight {
        return ReconcileAction::WaitInFlight {
            pr: pr.number,
            blocking_pr: active_slots[0],
        };
    }
    if pr.behind_base {
        active_slots.push(pr.number);
        return ReconcileAction::UpdateBranch {
            pr: pr.number,
            expected_head_sha: pr.head_sha.clone(),
        };
    }
    if pr.checks == CheckState::Green {
        active_slots.push(pr.number);
        return ReconcileAction::Arm {
            pr: pr.number,
            expected_head_sha: pr.head_sha.clone(),
            reason: "eligible_serial_head".to_string(),
        };
    }
    ReconcileAction::Noop {
        pr: pr.number,
        reason: "checks_pending".to_string(),
    }
}

fn claim_existing_slots(
    policy: &QueuePolicy,
    state: &QueueState,
    eligible: &[&PrSnapshot],
    disarms: &mut Vec<ReconcileAction>,
    slot_actions: &mut Vec<ReconcileAction>,
) -> (Vec<u64>, BTreeSet<u64>) {
    let mut active_slots = Vec::new();
    let mut handled = BTreeSet::new();

    if let Some(pr) = state
        .in_flight_pr
        .and_then(|id| eligible.iter().copied().find(|p| p.number == id))
    {
        handled.insert(pr.number);
        active_slots.push(pr.number);
        push_in_flight_actions(pr, disarms, slot_actions);
    }

    for pr in eligible.iter().copied() {
        if !pr.armed || !handled.insert(pr.number) {
            continue;
        }
        if active_slots.len() < policy.max_in_flight {
            active_slots.push(pr.number);
            push_in_flight_actions(pr, disarms, slot_actions);
        } else {
            disarms.push(ReconcileAction::Disarm {
                pr: pr.number,
                reason: "exceeds_max_in_flight".to_string(),
            });
        }
    }

    (active_slots, handled)
}

fn count_post_reconcile_armed(prs: &[PrSnapshot], actions: &[ReconcileAction]) -> usize {
    let mut armed: BTreeSet<u64> = prs.iter().filter(|p| p.armed).map(|p| p.number).collect();
    for action in actions {
        match action {
            ReconcileAction::Disarm { pr, .. } => {
                armed.remove(pr);
            }
            ReconcileAction::Arm { pr, .. } => {
                armed.insert(*pr);
            }
            _ => {}
        }
    }
    armed.len()
}

/// Compute the deterministic merge-queue reconcile plan for one tick.
pub fn reconcile(policy: &QueuePolicy, state: &QueueState, prs: &[PrSnapshot]) -> ReconcilePlan {
    if let Err(fault) = policy.validate() {
        return ReconcilePlan {
            repo: state.repo.clone(),
            shadow: policy.shadow,
            base_state: state.base_state,
            in_flight_pr: state.in_flight_pr,
            actions: Vec::new(),
            faults: vec![fault.into_message()],
            serial_violation: false,
        };
    }

    // FIFO among eligible PRs: oldest ready PR by (created_at_epoch, number)
    // wins the serial slot; pending or ineligible older PRs do not head-of-line
    // block ready PRs.
    let mut sorted: Vec<&PrSnapshot> = prs.iter().collect();
    sorted.sort_by_key(|p| (p.created_at_epoch, p.number));

    let mut disarms = Vec::new();
    let mut slot_actions = Vec::new();
    let mut other_actions = Vec::new();
    let mut eligible = Vec::new();

    for pr in sorted {
        match eligibility_blocker(policy, state, pr) {
            Some((reason, _)) if pr.armed => disarms.push(ReconcileAction::Disarm {
                pr: pr.number,
                reason,
            }),
            Some((reason, true)) => other_actions.push(ReconcileAction::Noop {
                pr: pr.number,
                reason,
            }),
            Some((reason, false)) => other_actions.push(ReconcileAction::Hold {
                pr: pr.number,
                reason,
            }),
            None => eligible.push(pr),
        }
    }

    let (mut active_slots, handled) =
        claim_existing_slots(policy, state, &eligible, &mut disarms, &mut slot_actions);

    for pr in eligible
        .iter()
        .copied()
        .filter(|p| !handled.contains(&p.number))
    {
        slot_actions.push(action_for_eligible_unarmed(
            pr,
            policy.max_in_flight,
            &mut active_slots,
        ));
    }

    let mut actions = disarms;
    actions.extend(slot_actions);
    actions.extend(other_actions);

    let input_armed_count = prs.iter().filter(|p| p.armed).count();
    let post_armed_count = count_post_reconcile_armed(prs, &actions);
    let serial_violation =
        input_armed_count > policy.max_in_flight || post_armed_count > policy.max_in_flight;

    ReconcilePlan {
        repo: state.repo.clone(),
        shadow: policy.shadow,
        base_state: state.base_state,
        in_flight_pr: active_slots.first().copied(),
        actions,
        faults: Vec::new(),
        serial_violation,
    }
}

fn check_entry_repo(
    entry: &ShadowLedgerEntry,
    expected_repo: &mut Option<String>,
    reasons: &mut Vec<String>,
) {
    let repo = entry.repo.trim();
    if repo.is_empty() {
        reasons.push(format!(
            "empty_repo: entry at ts={} has empty repo",
            entry.ts_epoch
        ));
        return;
    }
    match expected_repo.as_deref() {
        Some(first) if repo != first => reasons.push(format!(
            "mixed_repo: entry at ts={} has repo '{repo}' != '{first}'",
            entry.ts_epoch
        )),
        Some(_) => {}
        None => *expected_repo = Some(repo.to_string()),
    }
}

fn check_ledger_entry(
    entry: &ShadowLedgerEntry,
    prev_ts: Option<u64>,
    expected_repo: &mut Option<String>,
    reasons: &mut Vec<String>,
) {
    check_entry_repo(entry, expected_repo, reasons);
    if let Some(prev) = prev_ts.filter(|&p| entry.ts_epoch < p) {
        reasons.push(format!(
            "non_monotonic_timestamp: entry ts={} < previous ts={prev}",
            entry.ts_epoch
        ));
    }
    if !entry.shadow {
        reasons.push(format!(
            "non_shadow_entry: entry at ts={} had shadow=false",
            entry.ts_epoch
        ));
    }
    if entry.serial_violation {
        reasons.push(format!(
            "serial_violation: entry at ts={} violated serial cap",
            entry.ts_epoch
        ));
    }
    if !entry.faults.is_empty() {
        reasons.push(format!(
            "faults_recorded: entry at ts={} had {} fault(s): {}",
            entry.ts_epoch,
            entry.faults.len(),
            entry.faults.join(", ")
        ));
    }
}

/// Verify that a shadow ledger satisfies the soak duration with zero faults.
///
/// Fails closed if:
/// - `entries` is empty (anti-vacuity),
/// - any entry has an empty `repo` or a different `repo` than the first entry,
/// - any entry timestamp moves backwards (`entry.ts_epoch < prev_ts`),
/// - timestamp span `max_ts - min_ts < min_secs`,
/// - any entry has `shadow == false`,
/// - any entry has `serial_violation == true`, or
/// - any entry recorded non-empty `faults`.
pub fn verify_shadow_window(entries: &[ShadowLedgerEntry], min_secs: u64) -> ShadowCheckResult {
    if entries.is_empty() {
        return ShadowCheckResult {
            passed: false,
            entry_count: 0,
            span_secs: 0,
            min_secs,
            reasons: vec!["empty_ledger: zero shadow entries".to_string()],
        };
    }

    let mut min_ts = u64::MAX;
    let mut max_ts = 0u64;
    let mut prev_ts: Option<u64> = None;
    let mut expected_repo: Option<String> = None;
    let mut reasons = Vec::new();

    for entry in entries {
        min_ts = min_ts.min(entry.ts_epoch);
        max_ts = max_ts.max(entry.ts_epoch);
        check_ledger_entry(entry, prev_ts, &mut expected_repo, &mut reasons);
        prev_ts = Some(entry.ts_epoch);
    }

    let span_secs = max_ts.saturating_sub(min_ts);
    if span_secs < min_secs {
        reasons.push(format!(
            "insufficient_window: span {span_secs}s < required {min_secs}s"
        ));
    }

    ShadowCheckResult {
        passed: reasons.is_empty(),
        entry_count: entries.len(),
        span_secs,
        min_secs,
        reasons,
    }
}
