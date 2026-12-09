//! FJ-SERVERLESS-001 W22a: provider-neutral behaviour contracts C-01 through C-05
//! and mutant-killing verification harnesses (spec §4, §10.1 W22a).

use crate::core::error::ForjarError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Identifier for provider-neutral webhook-pipeline contracts C-01 through C-05.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ContractId {
    C01,
    C02,
    C03,
    C04,
    C05,
}

impl ContractId {
    /// Canonical list of contracts covered by this module in specification order.
    pub const ALL: [Self; 5] = [Self::C01, Self::C02, Self::C03, Self::C04, Self::C05];

    /// Specification identifier string (e.g. `"C-01"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::C01 => "C-01",
            Self::C02 => "C-02",
            Self::C03 => "C-03",
            Self::C04 => "C-04",
            Self::C05 => "C-05",
        }
    }
}

impl fmt::Display for ContractId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Typed violation produced when a trace or configuration falsifies a contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractViolation {
    pub id: ContractId,
    pub detail: String,
}

impl ContractViolation {
    /// Construct a new violation for `id` with a diagnostic `detail`.
    pub fn new(id: ContractId, detail: impl Into<String>) -> Self {
        Self {
            id,
            detail: detail.into(),
        }
    }
}

impl fmt::Display for ContractViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} violated: {}", self.id, self.detail)
    }
}

impl std::error::Error for ContractViolation {}

impl From<ContractViolation> for ForjarError {
    fn from(err: ContractViolation) -> Self {
        Self::validation(err.to_string())
    }
}

/// Observed retry execution for a single workflow step (C-01).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetryObservation {
    pub step: String,
    pub attempts: u32,
    pub max_attempts: u32,
    pub total_wait_ms: u64,
    pub step_timeout_ms: u64,
}

/// Observed consumer idempotency run for one message id (C-02).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsumerRun {
    pub message_id: String,
    pub deliveries: u32,
    pub state_after_once: String,
    pub state_after_k: String,
    pub side_effects: u32,
}

/// Terminal disposition of an accepted message (C-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalState {
    Acked,
    DeadLettered,
}

/// Observed delivery and completion timestamps for a keyed message (C-04).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyedDelivery {
    pub key: String,
    pub send_seq: u64,
    pub delivered_at_ms: u64,
    pub completed_at_ms: u64,
}

/// Queue ack timeout versus consumer timeout declaration (C-05).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AckConfig {
    pub queue: String,
    pub ack_timeout_s: u64,
    pub consumer_timeout_s: u64,
}

/// Observed handler execution interval for a single message (C-05).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandlerSpan {
    pub message_id: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// Aggregated runtime/build trace evidence evaluated against C-01 through C-05.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContractEvidence {
    pub retries: Vec<RetryObservation>,
    pub consumer_runs: Vec<ConsumerRun>,
    pub accepted_messages: Vec<String>,
    pub terminal_states: BTreeMap<String, TerminalState>,
    pub keyed_deliveries: Vec<KeyedDelivery>,
    pub ack_configs: Vec<AckConfig>,
    pub handler_spans: Vec<HandlerSpan>,
}

fn ensure(
    cond: bool,
    id: ContractId,
    detail: impl FnOnce() -> String,
) -> Result<(), ContractViolation> {
    if cond {
        Ok(())
    } else {
        Err(ContractViolation::new(id, detail()))
    }
}

/// Verify C-01: attempts at most `max_attempts` and total wait strictly below `step_timeout_ms`.
pub fn verify_c01(retries: &[RetryObservation]) -> Result<(), ContractViolation> {
    for r in retries {
        let s = &r.step;
        ensure(r.attempts <= r.max_attempts, ContractId::C01, || {
            format!("{s}: attempts {} > {}", r.attempts, r.max_attempts)
        })?;
        ensure(r.total_wait_ms < r.step_timeout_ms, ContractId::C01, || {
            format!("{s}: wait {} >= {}", r.total_wait_ms, r.step_timeout_ms)
        })?;
    }
    Ok(())
}

/// Verify C-02: handling one message id `k` times produces the same state and exactly one effect.
pub fn verify_c02(runs: &[ConsumerRun]) -> Result<(), ContractViolation> {
    for r in runs {
        let exp = u32::from(r.deliveries > 0);
        ensure(r.side_effects == exp, ContractId::C02, || {
            format!("{}: effects {} != {exp}", r.message_id, r.side_effects)
        })?;
        let eq = r.deliveries == 0 || r.state_after_k == r.state_after_once;
        ensure(eq, ContractId::C02, || {
            format!("{}: state diverged", r.message_id)
        })?;
    }
    Ok(())
}

/// Verify C-03: every accepted message terminates as acknowledged or dead-lettered (conservation).
pub fn verify_c03(
    accepted: &[String],
    terminal: &BTreeMap<String, TerminalState>,
) -> Result<(), ContractViolation> {
    let mut seen = BTreeSet::new();
    for id in accepted {
        seen.insert(id.as_str());
        ensure(terminal.contains_key(id), ContractId::C03, || {
            format!("accepted '{id}' has no terminal state")
        })?;
    }
    ensure(terminal.len() == seen.len(), ContractId::C03, || {
        format!("terminal {} != accepted {}", terminal.len(), seen.len())
    })
}

/// Verify C-04: within each key, deliveries follow send order and wait for prior completion.
pub fn verify_c04(deliveries: &[KeyedDelivery]) -> Result<(), ContractViolation> {
    let mut last: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    for d in deliveries {
        let (k, seq) = (&d.key, d.send_seq);
        ensure(
            d.completed_at_ms >= d.delivered_at_ms,
            ContractId::C04,
            || format!("{k}#{seq}: completed before delivery"),
        )?;
        if let Some((prev_seq, prev_done)) = last.insert(k, (seq, d.completed_at_ms)) {
            ensure(seq > prev_seq, ContractId::C04, || {
                format!("{k}: seq {seq} <= {prev_seq}")
            })?;
            ensure(d.delivered_at_ms >= prev_done, ContractId::C04, || {
                format!("{k}#{seq}: started {} < {prev_done}", d.delivered_at_ms)
            })?;
        }
    }
    Ok(())
}

fn verify_ack_configs(configs: &[AckConfig]) -> Result<(), ContractViolation> {
    for c in configs {
        let min = c.consumer_timeout_s.checked_mul(6);
        let ok = c.consumer_timeout_s > 0 && min.is_some_and(|m| c.ack_timeout_s >= m);
        ensure(ok, ContractId::C05, || {
            format!(
                "{}: ack {} < 6*{}",
                c.queue, c.ack_timeout_s, c.consumer_timeout_s
            )
        })?;
    }
    Ok(())
}

fn verify_no_handler_overlap(spans: &[HandlerSpan]) -> Result<(), ContractViolation> {
    let mut by_msg: BTreeMap<&str, Vec<(u64, u64)>> = BTreeMap::new();
    for s in spans {
        ensure(s.end_ms >= s.start_ms, ContractId::C05, || {
            format!("{}: end {} < start {}", s.message_id, s.end_ms, s.start_ms)
        })?;
        by_msg
            .entry(&s.message_id)
            .or_default()
            .push((s.start_ms, s.end_ms));
    }
    for (id, mut wins) in by_msg {
        wins.sort_unstable();
        for w in wins.windows(2) {
            ensure(w[0].1 <= w[1].0, ContractId::C05, || {
                format!(
                    "{id}: overlap {}..{} / {}..{}",
                    w[0].0, w[0].1, w[1].0, w[1].1
                )
            })?;
        }
    }
    Ok(())
}

/// Verify C-05: `ack_timeout >= 6 * consumer_timeout` and no message in two handlers at once.
pub fn verify_c05(configs: &[AckConfig], spans: &[HandlerSpan]) -> Result<(), ContractViolation> {
    verify_ack_configs(configs)?;
    verify_no_handler_overlap(spans)
}

/// Verify all five webhook-pipeline contracts (C-01 through C-05) against `evidence`.
pub fn verify_all_c01_c05(evidence: &ContractEvidence) -> Result<(), Vec<ContractViolation>> {
    let checks = [
        verify_c01(&evidence.retries),
        verify_c02(&evidence.consumer_runs),
        verify_c03(&evidence.accepted_messages, &evidence.terminal_states),
        verify_c04(&evidence.keyed_deliveries),
        verify_c05(&evidence.ack_configs, &evidence.handler_spans),
    ];
    let violations: Vec<ContractViolation> = checks.into_iter().filter_map(Result::err).collect();
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::ErrorClass;

    fn reference_evidence() -> ContractEvidence {
        let json = serde_json::json!({
            "retries": [{"step": "to_consumer", "attempts": 3, "max_attempts": 3, "total_wait_ms": 7000, "step_timeout_ms": 10000}],
            "consumer_runs": [{"message_id": "del-1", "deliveries": 3, "state_after_once": "sha:abc", "state_after_k": "sha:abc", "side_effects": 1}],
            "accepted_messages": ["del-1", "del-2"],
            "terminal_states": {"del-1": "acked", "del-2": "dead_lettered"},
            "keyed_deliveries": [
                {"key": "paiml/forjar#42", "send_seq": 1, "delivered_at_ms": 100, "completed_at_ms": 250},
                {"key": "paiml/forjar#42", "send_seq": 2, "delivered_at_ms": 260, "completed_at_ms": 400}
            ],
            "ack_configs": [{"queue": "gh-agents", "ack_timeout_s": 180, "consumer_timeout_s": 30}],
            "handler_spans": [
                {"message_id": "del-1", "start_ms": 100, "end_ms": 250},
                {"message_id": "del-1", "start_ms": 300, "end_ms": 420}
            ]
        });
        serde_json::from_value(json).expect("valid reference evidence")
    }

    fn kill(expected: ContractId, mutate: impl FnOnce(&mut ContractEvidence)) {
        let mut ev = reference_evidence();
        mutate(&mut ev);
        let errs = verify_all_c01_c05(&ev).expect_err("seeded mutant must die");
        assert_eq!(errs.len(), 1);
        assert_eq!(errs[0].id, expected);
    }

    #[test]
    fn reference_trace_passes_all_c01_c05() {
        assert_eq!(verify_all_c01_c05(&reference_evidence()), Ok(()));
    }

    #[test]
    fn mutant_c01_killed_on_attempts_and_timeout() {
        kill(ContractId::C01, |e| e.retries[0].attempts = 4);
        kill(ContractId::C01, |e| e.retries[0].total_wait_ms = 10_000);
    }

    #[test]
    fn mutant_c02_killed_on_double_effect_and_divergent_state() {
        kill(ContractId::C02, |e| e.consumer_runs[0].side_effects = 2);
        kill(ContractId::C02, |e| {
            e.consumer_runs[0].state_after_k = "bad".into()
        });
    }

    #[test]
    fn mutant_c03_killed_on_dropped_and_unaccepted_message() {
        kill(ContractId::C03, |e| _ = e.terminal_states.remove("del-2"));
        kill(ContractId::C03, |e| {
            _ = e
                .terminal_states
                .insert("phantom".into(), TerminalState::Acked);
        });
    }

    #[test]
    fn mutant_c04_killed_on_reorder_overlap_and_negative_span() {
        kill(ContractId::C04, |e| e.keyed_deliveries[1].send_seq = 1);
        kill(ContractId::C04, |e| {
            e.keyed_deliveries[1].delivered_at_ms = 200
        });
        kill(ContractId::C04, |e| {
            e.keyed_deliveries[0].completed_at_ms = 50
        });
    }

    #[test]
    fn mutant_c05_killed_on_short_ack_and_overlapping_handlers() {
        kill(ContractId::C05, |e| e.ack_configs[0].ack_timeout_s = 179);
        kill(ContractId::C05, |e| e.handler_spans[1].start_ms = 200);
        kill(ContractId::C05, |e| e.handler_spans[0].end_ms = 50);
    }

    #[test]
    fn evidence_structs_round_trip_and_reject_unknown_fields() {
        let ev = reference_evidence();
        let base = serde_json::to_value(&ev).expect("to_value");
        assert_eq!(
            serde_json::from_value::<ContractEvidence>(base.clone()).expect("rt"),
            ev
        );
        let paths = [
            "",
            "/retries/0",
            "/consumer_runs/0",
            "/keyed_deliveries/0",
            "/ack_configs/0",
            "/handler_spans/0",
        ];
        for p in paths {
            let mut v = base.clone();
            v.pointer_mut(p).expect(p)["extra_key"] = serde_json::json!(1);
            let err = serde_json::from_value::<ContractEvidence>(v).expect_err(p);
            assert!(err.to_string().contains("extra_key"), "{p}: {err}");
        }
        let viol = serde_json::to_value(ContractViolation::new(ContractId::C01, "d")).expect("v");
        let mut bad = viol.clone();
        bad["extra_key"] = serde_json::json!(1);
        assert!(serde_json::from_value::<ContractViolation>(viol).is_ok());
        assert!(serde_json::from_value::<ContractViolation>(bad).is_err());
    }

    #[test]
    fn display_all_ids_and_forjar_error_conversion() {
        let names: Vec<&str> = ContractId::ALL.iter().map(|c| c.as_str()).collect();
        assert_eq!(names, ["C-01", "C-02", "C-03", "C-04", "C-05"]);
        let v = ContractViolation::new(ContractId::C05, "ack too short");
        assert_eq!(v.to_string(), "C-05 violated: ack too short");
        let err: &dyn std::error::Error = &v;
        assert!(err.source().is_none());
        let fe = ForjarError::from(v);
        assert_eq!(fe.class(), ErrorClass::Validation);
        assert!(fe.to_string().contains("C-05 violated: ack too short"));
    }
}
