//! FJ-SERVERLESS-001 M01: `merge_queue` neutral declaration schema (`mq_*` keys, §2.1)
//! and SHACL-equivalent shape validators N18 through N23 (§3.3).

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

fn norm_actor(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

fn has_duplicate_str(items: &[String]) -> bool {
    let mut seen = BTreeSet::new();
    items.iter().any(|s| !seen.insert(s.as_str()))
}

fn has_duplicate_norm(items: &[String]) -> bool {
    let mut seen = BTreeSet::new();
    items.iter().any(|s| !seen.insert(norm_actor(s)))
}

/// Default operator-authorized hotfix actors per FJ-SERVERLESS-001 §3.3 N22.
pub const DEFAULT_HOTFIX_ACTORS: &[&str] = &["arbiter-cop", "noahgift"];

/// Maximum required-check timeout permitted by N18 (seconds).
pub const MAX_CHECK_TIMEOUT_SECS: u32 = 7200;

/// Maximum batch size permitted by N19.
pub const MAX_BATCH_SIZE: u32 = 16;

/// Maximum speculation depth permitted by N19.
pub const MAX_SPECULATION_DEPTH: u32 = 4;

/// Nested `mq_entry:` rule mapping of a `merge_queue` resource (§2.1, N23).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MqEntryRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_approvals: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt_bound_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trailer: Option<String>,
}

/// `type: merge_queue` declaration schema (FJ-SERVERLESS-001 §2.1 `mq_*` keys).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeQueueSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mq_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mq_repos: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mq_events: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mq_workflow: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mq_identity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mq_merge_as: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mq_required_checks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mq_entry: Option<MqEntryRule>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mq_priorities: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mq_hotfix_actors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mq_batch_max: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mq_speculation_depth: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mq_bisect: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mq_check_timeout_s: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mq_flake_retries: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mq_method: Option<String>,
    /// Forbidden polling interval key checked explicitly by N21.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mq_poll_interval_s: Option<u32>,
}

/// Shape identifier for FJ-SERVERLESS-001 §3.3 merge-queue rules N18–N23.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MqShapeId {
    N18,
    N19,
    N20,
    N21,
    N22,
    N23,
}

impl fmt::Display for MqShapeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::N18 => f.write_str("N18_MqRequiredChecksDeclared"),
            Self::N19 => f.write_str("N19_MqBatchCapped"),
            Self::N20 => f.write_str("N20_MqMergeIdentityNotAuthor"),
            Self::N21 => f.write_str("N21_MqEventFedNoPolling"),
            Self::N22 => f.write_str("N22_MqHotfixActorsBounded"),
            Self::N23 => f.write_str("N23_MqEntryReceiptBound"),
        }
    }
}

/// Typed violation produced by [`validate_merge_queue_shapes`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MqShapeViolation {
    pub shape: MqShapeId,
    pub field: &'static str,
    pub detail: String,
}

impl fmt::Display for MqShapeViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({}): {}", self.shape, self.field, self.detail)
    }
}

impl std::error::Error for MqShapeViolation {}

/// Cross-resource context required to check N20, N21, and N22 on a [`MergeQueueSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MqWiringContext<'a> {
    /// `identity_for` of the referenced `mq_identity` (`service_identity`) resource.
    pub identity_for: Option<&'a str>,
    /// `queue_ordered` of the referenced `mq_events` (`queue`) resource.
    pub events_queue_ordered: Option<bool>,
    /// Operator-approved hotfix actor logins (N22; defaults to [`DEFAULT_HOTFIX_ACTORS`]).
    pub allowed_hotfix_actors: &'a [&'a str],
}

/// Parse a YAML mapping of `mq_*` keys into [`MergeQueueSpec`] with `deny_unknown_fields`.
pub fn parse_merge_queue_yaml(yaml: &str) -> Result<MergeQueueSpec, serde_yaml_ng::Error> {
    serde_yaml_ng::from_str(yaml)
}

/// Validate all six merge-queue shapes N18–N23 on `spec` and its cross-resource wiring `ctx`.
/// Returns an empty vector iff every shape holds.
pub fn validate_merge_queue_shapes(
    spec: &MergeQueueSpec,
    ctx: &MqWiringContext<'_>,
) -> Vec<MqShapeViolation> {
    let mut out = Vec::new();
    check_n18(spec, &mut out);
    check_n19(spec, &mut out);
    check_n20(spec, ctx, &mut out);
    check_n21(spec, ctx, &mut out);
    check_n22(spec, ctx, &mut out);
    check_n23(spec, &mut out);
    out
}

fn push(
    out: &mut Vec<MqShapeViolation>,
    shape: MqShapeId,
    field: &'static str,
    detail: impl Into<String>,
) {
    out.push(MqShapeViolation {
        shape,
        field,
        detail: detail.into(),
    });
}

fn check_n18(spec: &MergeQueueSpec, out: &mut Vec<MqShapeViolation>) {
    if spec.mq_required_checks.is_empty() {
        push(
            out,
            MqShapeId::N18,
            "mq_required_checks",
            "at least one required check must be declared",
        );
    } else {
        if spec
            .mq_required_checks
            .iter()
            .any(|c| c.is_empty() || c.chars().any(char::is_whitespace))
        {
            push(
                out,
                MqShapeId::N18,
                "mq_required_checks",
                "each required check must match ^\\S+$ (non-empty, no whitespace)",
            );
        }
        if has_duplicate_str(&spec.mq_required_checks) {
            push(
                out,
                MqShapeId::N18,
                "mq_required_checks",
                "required checks must not contain duplicates",
            );
        }
    }
    match spec.mq_check_timeout_s {
        Some(t) if (1..=MAX_CHECK_TIMEOUT_SECS).contains(&t) => {}
        Some(t) => push(
            out,
            MqShapeId::N18,
            "mq_check_timeout_s",
            format!("timeout {t}s must be in 1..={MAX_CHECK_TIMEOUT_SECS}"),
        ),
        None => push(
            out,
            MqShapeId::N18,
            "mq_check_timeout_s",
            "check timeout must be declared",
        ),
    }
}

fn check_n19(spec: &MergeQueueSpec, out: &mut Vec<MqShapeViolation>) {
    match spec.mq_batch_max {
        Some(b) if (1..=MAX_BATCH_SIZE).contains(&b) => {}
        Some(b) => push(
            out,
            MqShapeId::N19,
            "mq_batch_max",
            format!("batch_max {b} must be in 1..={MAX_BATCH_SIZE}"),
        ),
        None => push(out, MqShapeId::N19, "mq_batch_max", "batch_max is required"),
    }
    if let Some(d) = spec.mq_speculation_depth {
        if !(1..=MAX_SPECULATION_DEPTH).contains(&d) {
            push(
                out,
                MqShapeId::N19,
                "mq_speculation_depth",
                format!("speculation_depth {d} must be in 1..={MAX_SPECULATION_DEPTH}"),
            );
        }
    }
    if !matches!(
        spec.mq_bisect.as_deref(),
        Some("parallel_prefix" | "binary")
    ) {
        push(
            out,
            MqShapeId::N19,
            "mq_bisect",
            "bisect must be 'parallel_prefix' or 'binary'",
        );
    }
}

fn check_n20(spec: &MergeQueueSpec, ctx: &MqWiringContext<'_>, out: &mut Vec<MqShapeViolation>) {
    if spec.mq_merge_as.as_deref() != Some("app") {
        push(
            out,
            MqShapeId::N20,
            "mq_merge_as",
            "merge_as must be 'app' (never the PR author)",
        );
    }
    let has_identity = spec
        .mq_identity
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    if !has_identity || ctx.identity_for != Some("merge") {
        push(
            out,
            MqShapeId::N20,
            "mq_identity",
            "identity must reference a service_identity with identity_for == 'merge'",
        );
    }
    if spec.mq_method.as_deref() != Some("fast_forward_tested_commit") {
        push(
            out,
            MqShapeId::N20,
            "mq_method",
            "method must be 'fast_forward_tested_commit'",
        );
    }
}

fn check_n21(spec: &MergeQueueSpec, ctx: &MqWiringContext<'_>, out: &mut Vec<MqShapeViolation>) {
    let has_events = spec
        .mq_events
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    if !has_events || ctx.events_queue_ordered != Some(true) {
        push(
            out,
            MqShapeId::N21,
            "mq_events",
            "events must reference an ordered queue (queue_ordered == true)",
        );
    }
    if spec.mq_poll_interval_s.is_some() {
        push(
            out,
            MqShapeId::N21,
            "mq_poll_interval_s",
            "polling is forbidden; merge queue must be event-fed only",
        );
    }
}

fn check_n22(spec: &MergeQueueSpec, ctx: &MqWiringContext<'_>, out: &mut Vec<MqShapeViolation>) {
    if spec.mq_priorities.is_empty()
        || spec
            .mq_priorities
            .iter()
            .any(|p| !matches!(p.as_str(), "hotfix" | "normal"))
    {
        push(
            out,
            MqShapeId::N22,
            "mq_priorities",
            "priorities must be a non-empty subset of ['hotfix', 'normal']",
        );
    } else if has_duplicate_str(&spec.mq_priorities) {
        push(
            out,
            MqShapeId::N22,
            "mq_priorities",
            "priorities must not contain duplicates",
        );
    }
    let allowed: BTreeSet<String> = ctx
        .allowed_hotfix_actors
        .iter()
        .map(|a| norm_actor(a))
        .filter(|a| !a.is_empty())
        .collect();
    if spec.mq_hotfix_actors.is_empty()
        || spec
            .mq_hotfix_actors
            .iter()
            .any(|a| !allowed.contains(&norm_actor(a)))
    {
        push(
            out,
            MqShapeId::N22,
            "mq_hotfix_actors",
            "hotfix_actors must be non-empty and restricted to operator-approved actors",
        );
    } else if has_duplicate_norm(&spec.mq_hotfix_actors) {
        push(
            out,
            MqShapeId::N22,
            "mq_hotfix_actors",
            "hotfix_actors must not contain duplicate actors",
        );
    }
}

fn check_n23(spec: &MergeQueueSpec, out: &mut Vec<MqShapeViolation>) {
    let Some(entry) = spec.mq_entry.as_ref() else {
        push(
            out,
            MqShapeId::N23,
            "mq_entry",
            "mq_entry receipt & trailer rule is required",
        );
        return;
    };
    if entry.receipt.as_deref() != Some("prah-quorum") {
        push(
            out,
            MqShapeId::N23,
            "mq_entry.receipt",
            "receipt must be 'prah-quorum'",
        );
    }
    if entry.receipt_bound_to.as_deref() != Some("head_sha") {
        push(
            out,
            MqShapeId::N23,
            "mq_entry.receipt_bound_to",
            "receipt_bound_to must be 'head_sha'",
        );
    }
    if entry.trailer.as_deref() != Some("Pmat-Ticket") {
        push(
            out,
            MqShapeId::N23,
            "mq_entry.trailer",
            "trailer must be 'Pmat-Ticket'",
        );
    }
}

#[cfg(test)]
#[path = "mq_spec_tests.rs"]
mod tests;
