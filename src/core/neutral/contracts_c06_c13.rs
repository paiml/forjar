//! FJ-SERVERLESS-001 W22b: provider-neutral webhook contracts C-06..C-09 & C-13
//! and seeded-mutant verification harnesses (§4, §10.1).

use super::event_fixtures::verify_github_signature;
use super::trace_context::TraceContext;
use crate::core::error::ForjarError;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Behaviour contract identifiers covered by W22b (spec §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PipelineContractId {
    C06,
    C07,
    C08,
    C09,
    C13,
}

impl PipelineContractId {
    /// Canonical ordered list of all W22b contracts.
    pub const ALL: &'static [Self] = &[Self::C06, Self::C07, Self::C08, Self::C09, Self::C13];

    /// Stable contract identifier string matching spec §4.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::C06 => "C-06",
            Self::C07 => "C-07",
            Self::C08 => "C-08",
            Self::C09 => "C-09",
            Self::C13 => "C-13",
        }
    }
}

impl fmt::Display for PipelineContractId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Typed violation returned when a pipeline trace breaks a §4 contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineViolation {
    pub id: PipelineContractId,
    pub detail: String,
}

fn fail(id: PipelineContractId, detail: impl Into<String>) -> Result<(), PipelineViolation> {
    Err(PipelineViolation {
        id,
        detail: detail.into(),
    })
}

impl fmt::Display for PipelineViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "contract {} violated: {}", self.id, self.detail)
    }
}

impl std::error::Error for PipelineViolation {}

impl From<PipelineViolation> for ForjarError {
    fn from(err: PipelineViolation) -> Self {
        ForjarError::validation(err.to_string())
    }
}

/// One webhook ingress attempt observed at the receiver boundary (C-06).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureAttempt {
    pub delivery_id: String,
    pub raw_body: Vec<u8>,
    pub signature_header: String,
    pub reached_router: bool,
    pub http_status: u16,
}

/// Dead-lettered or redriven queue message (C-07).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DlqMessage {
    pub message_id: String,
    pub payload: Vec<u8>,
}

/// End-to-end W3C `traceparent` headers across receive -> queue -> consumer (C-08).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceChain {
    pub receive_traceparent: String,
    pub queue_traceparent: String,
    pub consumer_traceparent: String,
}

/// Apply idempotency and pointer-last state-machine trace (C-09).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyTrace {
    pub first_apply_writes: usize,
    pub second_apply_writes: usize,
    pub replan_is_noop: bool,
    pub pointer_revision: String,
    pub checked_revisions: Vec<String>,
    pub pointer_moved_before_check: bool,
}

/// One deterministic step record in a workflow execution history (C-13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepRecord {
    pub state: String,
    pub kind: String,
    pub output_hash: String,
}

/// Full webhook pipeline trace evaluated across C-06..C-09 & C-13.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineTrace {
    pub secret: String,
    pub signature_attempts: Vec<SignatureAttempt>,
    pub dead_lettered: Vec<DlqMessage>,
    pub redriven: Vec<DlqMessage>,
    pub trace_chains: Vec<TraceChain>,
    pub apply: ApplyTrace,
    pub local_steps: Vec<StepRecord>,
    pub provider_steps: Vec<StepRecord>,
}

fn check_attempt<'a>(
    secret: &str,
    a: &'a SignatureAttempt,
    ids: &mut BTreeSet<&'a str>,
    digests: &mut BTreeSet<[u8; 32]>,
) -> Result<(), PipelineViolation> {
    use PipelineContractId::C06;
    if verify_github_signature(secret, &a.raw_body, &a.signature_header).is_err() {
        if a.reached_router {
            return fail(C06, format!("unverified '{}' routed", a.delivery_id));
        }
        if a.http_status != 401 {
            return fail(C06, format!("'{}' status {}", a.delivery_id, a.http_status));
        }
        return Ok(());
    }
    let digest = *blake3::hash(&a.raw_body).as_bytes();
    let fresh_id = ids.insert(a.delivery_id.as_str());
    let fresh_body = digests.insert(digest);
    if (!fresh_id || !fresh_body) && a.reached_router {
        return fail(C06, format!("replayed '{}' routed", a.delivery_id));
    }
    Ok(())
}

/// **C-06 (signature gate)**: valid constant-time HMAC-SHA256 required; bad sigs return 401; replays dropped.
pub fn verify_c06(secret: &str, attempts: &[SignatureAttempt]) -> Result<(), PipelineViolation> {
    let (mut ids, mut digests) = (BTreeSet::new(), BTreeSet::new());
    for a in attempts {
        check_attempt(secret, a, &mut ids, &mut digests)?;
    }
    Ok(())
}

/// **C-07 (redrive roundtrip)**: replay returns each DLQ message once, bytes unchanged.
pub fn verify_c07(dlq: &[DlqMessage], redriven: &[DlqMessage]) -> Result<(), PipelineViolation> {
    use PipelineContractId::C07;
    let expected: BTreeMap<&str, &[u8]> = dlq
        .iter()
        .map(|m| (m.message_id.as_str(), m.payload.as_slice()))
        .collect();
    let mut seen = BTreeSet::new();
    for m in redriven {
        if !seen.insert(m.message_id.as_str()) {
            return fail(C07, format!("'{}' redriven twice", m.message_id));
        }
        let Some(&orig) = expected.get(m.message_id.as_str()) else {
            return fail(C07, format!("'{}' not in DLQ", m.message_id));
        };
        if orig != m.payload.as_slice() {
            return fail(C07, format!("'{}' payload mutated", m.message_id));
        }
    }
    if seen.len() != expected.len() {
        return fail(C07, format!("redriven {}/{}", seen.len(), expected.len()));
    }
    Ok(())
}

fn parse_hop(hop: &str, raw: &str) -> Result<TraceContext, PipelineViolation> {
    TraceContext::parse_traceparent(raw).map_err(|e| PipelineViolation {
        id: PipelineContractId::C08,
        detail: format!("bad {hop}: {e}"),
    })
}

/// **C-08 (trace continuity)**: one valid W3C trace ID from receive through queue to consumer.
pub fn verify_c08(chains: &[TraceChain]) -> Result<(), PipelineViolation> {
    for (idx, c) in chains.iter().enumerate() {
        let r = parse_hop("receive", &c.receive_traceparent)?;
        let q = parse_hop("queue", &c.queue_traceparent)?;
        let cons = parse_hop("consumer", &c.consumer_traceparent)?;
        if r.trace_id != q.trace_id || q.trace_id != cons.trace_id {
            return fail(PipelineContractId::C08, format!("chain {idx} diverged"));
        }
    }
    Ok(())
}

/// **C-09 (apply idempotent, pointer last)**: second apply does 0 writes; channel never points to unchecked rev.
pub fn verify_c09(t: &ApplyTrace) -> Result<(), PipelineViolation> {
    use PipelineContractId::C09;
    if t.second_apply_writes != 0 {
        return fail(C09, format!("2nd apply {} writes", t.second_apply_writes));
    }
    if !t.replan_is_noop {
        return fail(C09, "re-plan was not NoOp");
    }
    if t.pointer_moved_before_check {
        return fail(C09, "pointer moved before check");
    }
    if !t.checked_revisions.iter().any(|r| r == &t.pointer_revision) {
        return fail(C09, format!("unchecked rev '{}'", t.pointer_revision));
    }
    Ok(())
}

/// **C-13 (render equivalence)**: same input/results yield identical local and provider step histories.
pub fn verify_c13(local: &[StepRecord], provider: &[StepRecord]) -> Result<(), PipelineViolation> {
    use PipelineContractId::C13;
    if local.len() != provider.len() {
        return fail(C13, format!("steps {} != {}", local.len(), provider.len()));
    }
    for (i, (l, p)) in local.iter().zip(provider.iter()).enumerate() {
        if l != p {
            return fail(C13, format!("step {i}: '{}' != '{}'", l.state, p.state));
        }
    }
    Ok(())
}

/// Evaluate all five W22b contracts (C-06, C-07, C-08, C-09, C-13) on `trace`.
pub fn verify_all_c06_c13(trace: &PipelineTrace) -> Vec<PipelineViolation> {
    [
        verify_c06(&trace.secret, &trace.signature_attempts),
        verify_c07(&trace.dead_lettered, &trace.redriven),
        verify_c08(&trace.trace_chains),
        verify_c09(&trace.apply),
        verify_c13(&trace.local_steps, &trace.provider_steps),
    ]
    .into_iter()
    .filter_map(Result::err)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::ErrorClass;
    use crate::core::neutral::event_fixtures::{sign_github_payload, TEST_WEBHOOK_SECRET};
    use crate::core::neutral::trace_context::{SpanId, TraceId};
    use PipelineContractId::{C06, C07, C08, C09, C13};

    fn tp(epoch: u32, span_byte: u8) -> String {
        let tid = TraceId::from_epoch_and_entropy(epoch, [0xab; 12]).expect("tid");
        let sid = SpanId::from_bytes([span_byte; 8]).expect("sid");
        TraceContext::root(tid, sid).to_traceparent()
    }

    fn att(id: &str, body: &[u8], sig: &str, routed: bool, status: u16) -> SignatureAttempt {
        SignatureAttempt {
            delivery_id: id.into(),
            raw_body: body.to_vec(),
            signature_header: sig.into(),
            reached_router: routed,
            http_status: status,
        }
    }

    fn reference_trace() -> PipelineTrace {
        let body = br#"{"action":"opened","number":42}"#;
        let ok_sig = sign_github_payload(TEST_WEBHOOK_SECRET, body).expect("sig");
        let bad_sig = sign_github_payload(TEST_WEBHOOK_SECRET, b"tampered").expect("bad");
        let msg = DlqMessage {
            message_id: "m-1".into(),
            payload: b"poison".to_vec(),
        };
        let steps = vec![
            StepRecord {
                state: "route".into(),
                kind: "choice".into(),
                output_hash: "h1".into(),
            },
            StepRecord {
                state: "send".into(),
                kind: "task".into(),
                output_hash: "h2".into(),
            },
        ];
        PipelineTrace {
            secret: TEST_WEBHOOK_SECRET.into(),
            signature_attempts: vec![
                att("del-1", body, &ok_sig, true, 202),
                att("del-bad", body, &bad_sig, false, 401),
                att("del-1", body, &ok_sig, false, 200),
            ],
            dead_lettered: vec![msg.clone()],
            redriven: vec![msg],
            trace_chains: vec![TraceChain {
                receive_traceparent: tp(1_700_000_000, 1),
                queue_traceparent: tp(1_700_000_000, 2),
                consumer_traceparent: tp(1_700_000_000, 3),
            }],
            apply: ApplyTrace {
                first_apply_writes: 2,
                second_apply_writes: 0,
                replan_is_noop: true,
                pointer_revision: "rev-2".into(),
                checked_revisions: vec!["rev-1".into(), "rev-2".into()],
                pointer_moved_before_check: false,
            },
            local_steps: steps.clone(),
            provider_steps: steps,
        }
    }

    fn kill(expected: PipelineContractId, mutate: impl FnOnce(&mut PipelineTrace)) {
        let mut trace = reference_trace();
        mutate(&mut trace);
        let vs = verify_all_c06_c13(&trace);
        assert_eq!(vs.len(), 1, "expected 1 violation, got {vs:?}");
        assert_eq!(vs[0].id, expected);
    }

    #[test]
    fn reference_trace_satisfies_all_c06_c13() {
        assert_eq!(verify_all_c06_c13(&reference_trace()), Vec::new());
        assert_eq!(PipelineContractId::ALL.len(), 5);
        for id in PipelineContractId::ALL {
            assert_eq!(id.to_string(), id.as_str());
        }
    }

    #[test]
    fn mutant_c06_signature_gate_and_replay_killed() {
        kill(C06, |t| t.signature_attempts[1].reached_router = true);
        kill(C06, |t| t.signature_attempts[1].http_status = 200);
        kill(C06, |t| t.signature_attempts[2].reached_router = true);
    }

    #[test]
    fn mutant_c07_redrive_roundtrip_killed() {
        kill(C07, |t| t.redriven[0].payload = b"corrupt".to_vec());
        kill(C07, |t| t.redriven.push(t.redriven[0].clone()));
        kill(C07, |t| t.redriven.clear());
        kill(C07, |t| t.redriven[0].message_id = "ghost".into());
    }

    #[test]
    fn mutant_c08_trace_continuity_killed() {
        kill(C08, |t| t.trace_chains[0].consumer_traceparent = tp(9, 3));
        kill(C08, |t| t.trace_chains[0].queue_traceparent = "bad".into());
    }

    #[test]
    fn mutant_c09_apply_idempotency_and_pointer_last_killed() {
        kill(C09, |t| t.apply.second_apply_writes = 1);
        kill(C09, |t| t.apply.replan_is_noop = false);
        kill(C09, |t| t.apply.pointer_moved_before_check = true);
        kill(C09, |t| t.apply.pointer_revision = "rev-99".into());
    }

    #[test]
    fn mutant_c13_render_equivalence_killed() {
        kill(C13, |t| t.provider_steps[1].output_hash = "drift".into());
        kill(C13, |t| t.provider_steps.truncate(1));
    }

    #[test]
    fn violation_display_and_forjar_error_conversion() {
        let v = PipelineViolation {
            id: C06,
            detail: "bad hmac".into(),
        };
        assert_eq!(v.to_string(), "contract C-06 violated: bad hmac");
        let err: ForjarError = v.into();
        assert_eq!(err.class(), ErrorClass::Validation);
        assert!(err.to_string().contains("C-06"));
    }
}
