//! FJ-SERVERLESS-001 W27: shadow-compare logic against recorded event fixtures
//! and rollout cutover gate report (spec §10.1 W27).

use crate::core::error::ForjarError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// One observed decision emitted by either the polling or webhook execution path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedDecision {
    pub event_id: String,
    pub action: String,
    pub target: String,
    pub api_calls: u32,
}

/// Classification of a discrepancy between polling and webhook shadow runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DivergenceReason {
    MissingInWebhook,
    MissingInPolling,
    ActionMismatch,
    TargetMismatch,
}

/// One per-event divergence recorded during a shadow comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShadowDivergence {
    pub event_id: String,
    pub polling: Option<ObservedDecision>,
    pub webhook: Option<ObservedDecision>,
    pub reason: DivergenceReason,
}

/// Summary report comparing a polling run against a shadow webhook run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShadowReport {
    pub total_events: usize,
    pub matched: usize,
    pub divergences: Vec<ShadowDivergence>,
    pub polling_api_calls: u64,
    pub webhook_api_calls: u64,
    pub cutover_ready: bool,
}

/// Cutover gate verdict for promoting webhook delivery over polling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RolloutDecision {
    Hold(String),
    Promote,
}

/// Typed validation errors for shadow comparison inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShadowError {
    EmptyInput,
    DuplicateEventId(String),
}

impl fmt::Display for ShadowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "shadow comparison requires at least one event"),
            Self::DuplicateEventId(id) => {
                write!(f, "duplicate event_id '{id}' in shadow decision stream")
            }
        }
    }
}

impl std::error::Error for ShadowError {}

impl From<ShadowError> for ForjarError {
    fn from(err: ShadowError) -> Self {
        Self::validation(err.to_string())
    }
}

fn index_decisions(
    decisions: &[ObservedDecision],
) -> Result<(BTreeMap<&str, &ObservedDecision>, u64), ShadowError> {
    let mut indexed = BTreeMap::new();
    let mut total_api_calls: u64 = 0;
    for decision in decisions {
        if indexed
            .insert(decision.event_id.as_str(), decision)
            .is_some()
        {
            return Err(ShadowError::DuplicateEventId(decision.event_id.clone()));
        }
        total_api_calls = total_api_calls.saturating_add(u64::from(decision.api_calls));
    }
    Ok((indexed, total_api_calls))
}

fn compare_pair(
    event_id: &str,
    polling: Option<&ObservedDecision>,
    webhook: Option<&ObservedDecision>,
) -> Option<ShadowDivergence> {
    match (polling, webhook) {
        (Some(p), None) => Some(ShadowDivergence {
            event_id: event_id.into(),
            polling: Some(p.clone()),
            webhook: None,
            reason: DivergenceReason::MissingInWebhook,
        }),
        (None, Some(w)) => Some(ShadowDivergence {
            event_id: event_id.into(),
            polling: None,
            webhook: Some(w.clone()),
            reason: DivergenceReason::MissingInPolling,
        }),
        (Some(p), Some(w)) if p.action != w.action => Some(ShadowDivergence {
            event_id: event_id.into(),
            polling: Some(p.clone()),
            webhook: Some(w.clone()),
            reason: DivergenceReason::ActionMismatch,
        }),
        (Some(p), Some(w)) if p.target != w.target => Some(ShadowDivergence {
            event_id: event_id.into(),
            polling: Some(p.clone()),
            webhook: Some(w.clone()),
            reason: DivergenceReason::TargetMismatch,
        }),
        _ => None,
    }
}

/// Compare recorded polling and webhook shadow runs in deterministic `event_id` order.
pub fn compare_shadow_runs(
    polling: &[ObservedDecision],
    webhook: &[ObservedDecision],
) -> Result<ShadowReport, ShadowError> {
    if polling.is_empty() && webhook.is_empty() {
        return Err(ShadowError::EmptyInput);
    }
    let (poll_map, polling_api_calls) = index_decisions(polling)?;
    let (hook_map, webhook_api_calls) = index_decisions(webhook)?;

    let all_ids: BTreeSet<&str> = poll_map.keys().chain(hook_map.keys()).copied().collect();

    let mut matched = 0usize;
    let mut divergences = Vec::new();
    for event_id in &all_ids {
        let poll = poll_map.get(event_id).copied();
        let hook = hook_map.get(event_id).copied();
        match compare_pair(event_id, poll, hook) {
            Some(div) => divergences.push(div),
            None => matched += 1,
        }
    }

    let cutover_ready = divergences.is_empty() && webhook_api_calls <= polling_api_calls;
    Ok(ShadowReport {
        total_events: all_ids.len(),
        matched,
        divergences,
        polling_api_calls,
        webhook_api_calls,
        cutover_ready,
    })
}

/// Evaluate whether a shadow comparison report satisfies rollout promotion gates.
pub fn evaluate_cutover_gate(report: &ShadowReport, min_events: usize) -> RolloutDecision {
    if report.total_events < min_events {
        return RolloutDecision::Hold(format!(
            "insufficient shadow sample: {} events < minimum {min_events}",
            report.total_events
        ));
    }
    if !report.divergences.is_empty() {
        return RolloutDecision::Hold(format!(
            "{} shadow divergence(s) detected",
            report.divergences.len()
        ));
    }
    if report.webhook_api_calls > report.polling_api_calls {
        return RolloutDecision::Hold(format!(
            "webhook API call regression: {} > polling {}",
            report.webhook_api_calls, report.polling_api_calls
        ));
    }
    RolloutDecision::Promote
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::ErrorClass;
    use std::error::Error;

    fn decision(event_id: &str, action: &str, target: &str, api_calls: u32) -> ObservedDecision {
        ObservedDecision {
            event_id: event_id.into(),
            action: action.into(),
            target: target.into(),
            api_calls,
        }
    }

    #[test]
    fn identical_decisions_with_fewer_webhook_calls_promote() {
        let polling = vec![
            decision("evt-02", "apply", "svc/web", 12),
            decision("evt-01", "noop", "svc/api", 8),
        ];
        let webhook = vec![
            decision("evt-01", "noop", "svc/api", 1),
            decision("evt-02", "apply", "svc/web", 2),
        ];

        let report = compare_shadow_runs(&polling, &webhook).expect("valid shadow run");
        assert_eq!(report.total_events, 2);
        assert_eq!(report.matched, 2);
        assert!(report.divergences.is_empty());
        assert_eq!(report.polling_api_calls, 20);
        assert_eq!(report.webhook_api_calls, 3);
        assert!(report.cutover_ready);
        assert_eq!(evaluate_cutover_gate(&report, 2), RolloutDecision::Promote);
    }

    #[test]
    fn divergence_reasons_are_classified_and_hold_rollout() {
        let polling = vec![
            decision("evt-1", "apply", "svc/a", 4),
            decision("evt-2", "apply", "svc/b", 4),
            decision("evt-3", "apply", "svc/c", 4),
        ];
        let webhook = vec![
            decision("evt-2", "destroy", "svc/b", 1),
            decision("evt-3", "apply", "svc/other", 1),
            decision("evt-4", "apply", "svc/d", 1),
        ];

        let report = compare_shadow_runs(&polling, &webhook).expect("divergent report");
        assert_eq!(report.total_events, 4);
        assert_eq!(report.matched, 0);
        assert!(!report.cutover_ready);

        let reasons: Vec<(&str, DivergenceReason)> = report
            .divergences
            .iter()
            .map(|d| (d.event_id.as_str(), d.reason))
            .collect();
        assert_eq!(
            reasons,
            vec![
                ("evt-1", DivergenceReason::MissingInWebhook),
                ("evt-2", DivergenceReason::ActionMismatch),
                ("evt-3", DivergenceReason::TargetMismatch),
                ("evt-4", DivergenceReason::MissingInPolling),
            ]
        );
        assert!(report.divergences[0].webhook.is_none());
        assert!(report.divergences[3].polling.is_none());

        let gate = evaluate_cutover_gate(&report, 1);
        assert!(matches!(gate, RolloutDecision::Hold(msg) if msg.contains("4 shadow divergence")));
    }

    #[test]
    fn rejects_empty_duplicates_insufficient_sample_and_api_regression() {
        assert_eq!(compare_shadow_runs(&[], &[]), Err(ShadowError::EmptyInput));

        let dup_poll = vec![
            decision("evt-dup", "apply", "svc/a", 2),
            decision("evt-dup", "apply", "svc/a", 2),
        ];
        assert_eq!(
            compare_shadow_runs(&dup_poll, &[]),
            Err(ShadowError::DuplicateEventId("evt-dup".into()))
        );

        let single = vec![decision("evt-1", "apply", "svc/a", 2)];
        let dup_hook = vec![
            decision("evt-x", "apply", "svc/a", 1),
            decision("evt-x", "apply", "svc/a", 1),
        ];
        assert_eq!(
            compare_shadow_runs(&single, &dup_hook),
            Err(ShadowError::DuplicateEventId("evt-x".into()))
        );

        let small = compare_shadow_runs(&single, &single).expect("small report");
        assert!(matches!(
            evaluate_cutover_gate(&small, 5),
            RolloutDecision::Hold(msg) if msg.contains("insufficient shadow sample")
        ));

        let regressed_hook = vec![decision("evt-1", "apply", "svc/a", 5)];
        let regressed = compare_shadow_runs(&single, &regressed_hook).expect("regressed report");
        assert!(!regressed.cutover_ready);
        assert!(matches!(
            evaluate_cutover_gate(&regressed, 1),
            RolloutDecision::Hold(msg) if msg.contains("API call regression")
        ));
    }

    #[test]
    fn error_display_and_forjar_conversion() {
        let empty = ShadowError::EmptyInput;
        assert!(empty.source().is_none());
        assert!(empty.to_string().contains("at least one event"));
        assert_eq!(ForjarError::from(empty).class(), ErrorClass::Validation);

        let dup = ShadowError::DuplicateEventId("evt-99".into());
        assert!(dup.source().is_none());
        assert!(dup.to_string().contains("evt-99"));
        let fe: ForjarError = dup.into();
        assert_eq!(fe.class(), ErrorClass::Validation);
        assert!(fe.to_string().contains("evt-99"));
    }

    #[test]
    fn shadow_compare_structs_deny_unknown_fields() {
        fn assert_strict<
            T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
        >(
            item: &T,
            extra_key: &str,
        ) {
            let val = serde_json::to_value(item).expect("serialize");
            assert_eq!(
                serde_json::from_value::<T>(val.clone()).expect("roundtrip"),
                *item
            );
            let mut bad = val;
            bad[extra_key] = serde_json::json!(true);
            assert!(serde_json::from_value::<T>(bad)
                .unwrap_err()
                .to_string()
                .contains(extra_key));
        }

        let dec = decision("evt-1", "apply", "svc/a", 2);
        let div = ShadowDivergence {
            event_id: "evt-1".into(),
            polling: Some(dec.clone()),
            webhook: None,
            reason: DivergenceReason::MissingInWebhook,
        };
        let rep = compare_shadow_runs(std::slice::from_ref(&dec), std::slice::from_ref(&dec))
            .expect("report");
        assert_strict(&dec, "extra_decision");
        assert_strict(&div, "extra_divergence");
        assert_strict(&rep, "extra_report");
    }
}
