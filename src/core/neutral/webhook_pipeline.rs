//! FJ-SERVERLESS-001 W25: local end-to-end webhook pipeline (trimmed envelope,
//! FIFO deduplication, consumer refetch, and DLQ dead-lettering + replay).

use crate::core::error::ForjarError;
use crate::core::neutral::event_fixtures::verify_github_signature;
use crate::core::neutral::local_queue::{
    LocalQueueBroker, NackOutcome, QueueError, ReplayOutcome, SendRequest,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;

/// Trimmed event envelope queued by the receiver (no raw GitHub payload stored).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrimmedEnvelope {
    pub delivery_id: String,
    pub event_type: String,
    pub repo: String,
    pub pr_number: Option<u64>,
    pub traceparent: Option<String>,
    pub received_at_ms: u64,
}

/// Typed errors for webhook verification, queueing, and upstream refetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebhookPipelineError {
    UnauthorizedSignature,
    MissingDeliveryId,
    InvalidPayload(String),
    QueueError(String),
    RefetchFailed(String),
}

impl WebhookPipelineError {
    /// HTTP status code mapped from this pipeline error.
    pub fn http_status(&self) -> u16 {
        match self {
            Self::UnauthorizedSignature => 401,
            Self::MissingDeliveryId | Self::InvalidPayload(_) => 400,
            Self::QueueError(_) => 500,
            Self::RefetchFailed(_) => 502,
        }
    }
}

impl fmt::Display for WebhookPipelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnauthorizedSignature => write!(f, "unauthorized HMAC-SHA256 signature"),
            Self::MissingDeliveryId => write!(f, "missing x-github-delivery header"),
            Self::InvalidPayload(m) => write!(f, "invalid webhook payload: {m}"),
            Self::QueueError(m) => write!(f, "webhook queue error: {m}"),
            Self::RefetchFailed(m) => write!(f, "upstream refetch failed: {m}"),
        }
    }
}

impl std::error::Error for WebhookPipelineError {}

impl From<QueueError> for WebhookPipelineError {
    fn from(err: QueueError) -> Self {
        Self::QueueError(err.to_string())
    }
}

impl From<WebhookPipelineError> for ForjarError {
    fn from(err: WebhookPipelineError) -> Self {
        if matches!(err, WebhookPipelineError::RefetchFailed(_)) {
            ForjarError::connection(err.to_string())
        } else {
            ForjarError::validation(err.to_string())
        }
    }
}

/// Configuration for the webhook receiver endpoint (`secret` redacted in `Debug`).
#[derive(Clone, PartialEq, Eq)]
pub struct ReceiverConfig {
    pub secret: String,
    pub max_body_bytes: usize,
    pub queue_name: String,
}

impl fmt::Debug for ReceiverConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReceiverConfig")
            .field("secret", &"<redacted>")
            .field("max_body_bytes", &self.max_body_bytes)
            .field("queue_name", &self.queue_name)
            .finish()
    }
}

/// Upstream client used by the consumer to refetch full event details.
pub trait RefetchClient {
    fn refetch(&self, repo: &str, delivery_id: &str) -> Result<Value, WebhookPipelineError>;
}

/// Deterministic in-memory `RefetchClient` with poison/failure injection.
#[derive(Debug, Default)]
pub struct FakeRefetchClient {
    payloads: BTreeMap<(String, String), Value>,
    poisoned: BTreeMap<(String, String), String>,
}

impl FakeRefetchClient {
    pub fn insert(&mut self, r: &str, id: &str, body: Value) {
        self.payloads.insert((r.to_string(), id.to_string()), body);
    }
    pub fn set_poison(&mut self, r: &str, id: &str, reason: &str) {
        self.poisoned
            .insert((r.to_string(), id.to_string()), reason.to_string());
    }
    pub fn clear_poison(&mut self, r: &str, id: &str) {
        self.poisoned.remove(&(r.to_string(), id.to_string()));
    }
}

impl RefetchClient for FakeRefetchClient {
    fn refetch(&self, repo: &str, id: &str) -> Result<Value, WebhookPipelineError> {
        let key = (repo.to_string(), id.to_string());
        if let Some(reason) = self.poisoned.get(&key) {
            return Err(WebhookPipelineError::RefetchFailed(reason.clone()));
        }
        self.payloads
            .get(&key)
            .cloned()
            .ok_or_else(|| WebhookPipelineError::RefetchFailed(format!("not found: {repo}/{id}")))
    }
}

/// Outcome of polling and processing one message from the webhook queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsumeOutcome {
    Idle,
    Handled(TrimmedEnvelope, Value),
    Requeued(TrimmedEnvelope, u32, String),
    DeadLettered(TrimmedEnvelope, u32, String),
}

/// Verify HMAC-SHA256, build a trimmed envelope, and enqueue deduplicated by `delivery_id`.
pub fn receive_webhook(
    cfg: &ReceiverConfig,
    headers: &BTreeMap<String, String>,
    body: &[u8],
    now_ms: u64,
    queue: &mut LocalQueueBroker,
) -> Result<TrimmedEnvelope, WebhookPipelineError> {
    if cfg.secret.trim().is_empty() {
        return Err(WebhookPipelineError::UnauthorizedSignature);
    }
    if cfg.max_body_bytes == 0 || body.len() > cfg.max_body_bytes {
        return Err(invalid("body exceeds max_body_bytes or limit is zero"));
    }
    let sig =
        hdr(headers, "x-hub-signature-256")?.ok_or(WebhookPipelineError::UnauthorizedSignature)?;
    verify_github_signature(&cfg.secret, body, sig)
        .map_err(|_| WebhookPipelineError::UnauthorizedSignature)?;
    let delivery_id = hdr(headers, "x-github-delivery")?
        .ok_or(WebhookPipelineError::MissingDeliveryId)?
        .to_string();
    let event_type = hdr(headers, "x-github-event")?
        .ok_or_else(|| invalid("missing x-github-event"))?
        .to_string();
    let (repo, pr_number) = parse_repo_and_pr(body)?;
    let env = TrimmedEnvelope {
        delivery_id,
        event_type,
        repo,
        pr_number,
        traceparent: hdr(headers, "traceparent")?.map(str::to_string),
        received_at_ms: now_ms,
    };
    let encoded = serde_json::to_string(&env).map_err(|e| invalid(e.to_string()))?;
    // Deduplicate on signed-body BLAKE3 digest so replaying a captured signed body
    // under a fresh unsigned x-github-delivery header cannot bypass deduplication.
    let body_digest = blake3::hash(body).to_hex().to_string();
    let req = SendRequest::new(encoded)
        .with_group(format!("{}#{}", env.repo, env.pr_number.unwrap_or(0)))
        .with_dedup(body_digest);
    queue.send(&cfg.queue_name, req, now_ms / 1000)?;
    Ok(env)
}

/// Receive one trimmed envelope, refetch full event data, and ack or nack/dead-letter.
pub fn consume_one(
    queue: &mut LocalQueueBroker,
    queue_name: &str,
    refetch: &dyn RefetchClient,
    now_ms: u64,
    max_receive_count: u32,
) -> Result<ConsumeOutcome, WebhookPipelineError> {
    if max_receive_count == 0 {
        return Err(invalid("max_receive_count == 0"));
    }
    let now_s = now_ms / 1000;
    let Some(msg) = queue.receive(queue_name, 1, now_s)?.pop() else {
        return Ok(ConsumeOutcome::Idle);
    };
    let env: TrimmedEnvelope = match serde_json::from_str(&msg.body) {
        Ok(env) => env,
        Err(e) => {
            queue.nack(queue_name, &msg.receipt_handle, now_s)?;
            return Err(invalid(e.to_string()));
        }
    };
    let fetched = if msg.receive_count > max_receive_count {
        Err(WebhookPipelineError::RefetchFailed(
            "receive limit exceeded".into(),
        ))
    } else {
        refetch.refetch(&env.repo, &env.delivery_id)
    };
    match fetched {
        Ok(payload) => {
            queue.ack(queue_name, &msg.receipt_handle, now_s)?;
            Ok(ConsumeOutcome::Handled(env, payload))
        }
        Err(err) => Ok(match queue.nack(queue_name, &msg.receipt_handle, now_s)? {
            NackOutcome::Requeued => {
                ConsumeOutcome::Requeued(env, msg.receive_count, err.to_string())
            }
            NackOutcome::DeadLettered(_) => {
                ConsumeOutcome::DeadLettered(env, msg.receive_count, err.to_string())
            }
        }),
    }
}

/// Replay one dead-lettered message from `dlq_name` back into `target_queue`.
pub fn replay_dlq_one(
    queue: &mut LocalQueueBroker,
    dlq_name: &str,
    target_queue: &str,
    now_ms: u64,
) -> Result<ReplayOutcome, WebhookPipelineError> {
    queue
        .replay_dlq(dlq_name, target_queue, 1, now_ms / 1000)
        .map_err(WebhookPipelineError::from)
}

fn invalid(msg: impl Into<String>) -> WebhookPipelineError {
    WebhookPipelineError::InvalidPayload(msg.into())
}

fn hdr<'a>(
    headers: &'a BTreeMap<String, String>,
    name: &str,
) -> Result<Option<&'a str>, WebhookPipelineError> {
    let mut matches = headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim());
    let first = matches.next();
    if matches.next().is_some() {
        return Err(invalid(format!("duplicate header '{name}'")));
    }
    Ok(first.filter(|v| !v.is_empty()))
}

fn parse_repo_and_pr(body: &[u8]) -> Result<(String, Option<u64>), WebhookPipelineError> {
    let val: Value = serde_json::from_slice(body).map_err(|e| invalid(e.to_string()))?;
    if !val.is_object() {
        return Err(invalid("expected JSON object"));
    }
    let repo = val["repository"]["full_name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("missing repository.full_name"))?
        .into();
    let pr = val["number"]
        .as_u64()
        .or_else(|| val["pull_request"]["number"].as_u64());
    Ok((repo, pr))
}

#[cfg(test)]
mod tests {
    use super::{ConsumeOutcome as O, WebhookPipelineError as E, *};
    use crate::core::neutral::event_fixtures::{
        build_fixture, EventFixture, FixtureKind, TEST_WEBHOOK_SECRET,
    };
    use crate::core::neutral::local_queue::QueueConfig;
    use serde_json::json;

    const Q: &str = "webhook-events";
    const DLQ: &str = "webhook-events-dlq";

    fn setup() -> (LocalQueueBroker, ReceiverConfig) {
        let mut q = LocalQueueBroker::new();
        q.create_queue(QueueConfig::fifo(DLQ)).expect("dlq");
        let mut main = QueueConfig::fifo(Q);
        main.dead_letter_queue = Some(DLQ.into());
        main.max_deliveries = 3;
        q.create_queue(main).expect("main");
        (
            q,
            ReceiverConfig {
                secret: TEST_WEBHOOK_SECRET.into(),
                max_body_bytes: 512 * 1024,
                queue_name: Q.into(),
            },
        )
    }

    fn fx(secret: &str) -> EventFixture {
        build_fixture(FixtureKind::PrOpened, secret).expect("fx")
    }

    #[test]
    fn valid_signed_webhook_handled_once_and_duplicate_deduplicated() {
        let (mut q, c) = setup();
        let mut f = fx(TEST_WEBHOOK_SECRET);
        let tp = "00-675412340102030405060708090a0b0c-0000000000000001-01";
        f.headers.insert("traceparent".into(), tp.into());
        let e1 = receive_webhook(&c, &f.headers, f.body.as_bytes(), 1_000_000, &mut q).expect("1");
        let e2 = receive_webhook(&c, &f.headers, f.body.as_bytes(), 1_005_000, &mut q).expect("2");
        let mut replay = f.clone();
        replay
            .headers
            .insert("x-github-delivery".into(), "replayed-id".into());
        let _ = receive_webhook(
            &c,
            &replay.headers,
            replay.body.as_bytes(),
            1_006_000,
            &mut q,
        )
        .expect("replay");
        assert_eq!((&e1.delivery_id, e1.pr_number), (&e2.delivery_id, Some(42)));
        assert_eq!(e1.traceparent.as_deref(), Some(tp));
        assert_eq!(q.stats(Q, 1_006).expect("stats").ready, 1);
        let mut rf = FakeRefetchClient::default();
        rf.insert("paiml/forjar", &e1.delivery_id, json!({"state": "open"}));
        let out = consume_one(&mut q, Q, &rf, 1_010_000, 3).expect("c");
        assert!(matches!(out, O::Handled(_, p) if p["state"] == "open"));
        let idle = consume_one(&mut q, Q, &rf, 1_011_000, 3).expect("i");
        assert_eq!(idle, O::Idle);
    }

    #[test]
    fn bad_signature_rejected_with_unauthorized_401() {
        let (mut q, c) = setup();
        let f = fx("wrong-secret");
        let err =
            receive_webhook(&c, &f.headers, f.body.as_bytes(), 2_000_000, &mut q).unwrap_err();
        assert_eq!((err.http_status(), err), (401, E::UnauthorizedSignature));
        assert_eq!(q.stats(Q, 2_000).expect("stats").total, 0);
        let mut no_id = fx(TEST_WEBHOOK_SECRET);
        no_id.headers.remove("x-github-delivery");
        let b = no_id.body.as_bytes();
        let e2 = receive_webhook(&c, &no_id.headers, b, 2_000_000, &mut q).expect_err("id");
        assert_eq!(e2, E::MissingDeliveryId);
        assert!(ForjarError::from(e2).to_string().contains("delivery"));
    }

    #[test]
    fn poison_payload_dead_lettered_and_replayed_cleanly() {
        let (mut q, c) = setup();
        let f = fx(TEST_WEBHOOK_SECRET);
        let env = receive_webhook(&c, &f.headers, f.body.as_bytes(), 3_000_000, &mut q).expect("q");
        let mut rf = FakeRefetchClient::default();
        rf.insert("paiml/forjar", &env.delivery_id, json!({"ok": true}));
        rf.set_poison("paiml/forjar", &env.delivery_id, "upstream 503");
        for n in 1..=2 {
            let r = consume_one(&mut q, Q, &rf, 3_000_000 + u64::from(n) * 1000, 3).expect("n");
            assert!(matches!(r, O::Requeued(_, a, _) if a == n));
        }
        let dlq = consume_one(&mut q, Q, &rf, 3_005_000, 3).expect("d");
        assert!(matches!(dlq, O::DeadLettered(_, 3, _)));
        assert_eq!(q.stats(Q, 3_005).expect("q").total, 0);
        assert_eq!(q.stats(DLQ, 3_005).expect("d").ready, 1);
        rf.clear_poison("paiml/forjar", &env.delivery_id);
        let rep = replay_dlq_one(&mut q, DLQ, Q, 3_010_000).expect("replay");
        assert_eq!((rep.replayed, rep.remaining_in_dlq), (1, 0));
        let ok = consume_one(&mut q, Q, &rf, 3_011_000, 3).expect("ok");
        assert!(matches!(ok, O::Handled(_, p) if p["ok"] == true));
        assert_eq!(q.stats(Q, 3_011).expect("empty").total, 0);
    }

    #[test]
    fn validation_errors_malformed_nack_and_redacted_debug() {
        let (mut q, mut c) = setup();
        assert!(!format!("{c:?}").contains(TEST_WEBHOOK_SECRET));
        let f = fx(TEST_WEBHOOK_SECRET);
        c.max_body_bytes = 0;
        assert_eq!(
            receive_webhook(&c, &f.headers, f.body.as_bytes(), 1, &mut q)
                .unwrap_err()
                .http_status(),
            400
        );
        c.max_body_bytes = 4;
        assert_eq!(
            receive_webhook(&c, &f.headers, f.body.as_bytes(), 1, &mut q)
                .unwrap_err()
                .http_status(),
            400
        );
        c.max_body_bytes = 64 * 1024;
        let mut no_ev = f.clone();
        no_ev.headers.remove("x-github-event");
        assert!(matches!(
            receive_webhook(&c, &no_ev.headers, no_ev.body.as_bytes(), 1, &mut q),
            Err(E::InvalidPayload(_))
        ));
        assert!(parse_repo_and_pr(b"[]").is_err());
        assert!(parse_repo_and_pr(b"{}").is_err());
        // Malformed message on queue must be nacked (not leaked in-flight)
        q.send(
            Q,
            SendRequest::new("not-json")
                .with_group("g")
                .with_dedup("bad"),
            1,
        )
        .expect("s");
        let rf = FakeRefetchClient::default();
        assert!(consume_one(&mut q, Q, &rf, 2_000, 0).is_err());
        assert!(consume_one(&mut q, Q, &rf, 2_000, 3).is_err());
        assert_eq!(q.stats(Q, 2).expect("st").in_flight, 0);
        assert_eq!(
            replay_dlq_one(&mut q, DLQ, Q, 3_000)
                .expect("empty")
                .replayed,
            0
        );
        assert_eq!(E::QueueError("q".into()).http_status(), 500);
        let rf_err = E::RefetchFailed("boom".into());
        assert_eq!(rf_err.http_status(), 502);
        assert!(ForjarError::from(rf_err).to_string().contains("boom"));
        let mut dup_h = f.clone();
        dup_h.headers.insert("X-GitHub-Event".into(), "push".into());
        assert!(matches!(
            receive_webhook(&c, &dup_h.headers, dup_h.body.as_bytes(), 1, &mut q),
            Err(E::InvalidPayload(m)) if m.contains("duplicate header")
        ));
        c.secret.clear();
        assert_eq!(
            receive_webhook(&c, &f.headers, f.body.as_bytes(), 1, &mut q).unwrap_err(),
            E::UnauthorizedSignature
        );
        assert!(rf.refetch("paiml/forjar", "missing").is_err());
    }

    #[test]
    fn trimmed_envelope_denies_unknown_fields() {
        let env = TrimmedEnvelope {
            delivery_id: "del-1".into(),
            event_type: "pull_request".into(),
            repo: "paiml/forjar".into(),
            pr_number: Some(42),
            traceparent: Some("00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01".into()),
            received_at_ms: 1_000,
        };
        let val = serde_json::to_value(&env).expect("serialize TrimmedEnvelope");
        assert_eq!(
            serde_json::from_value::<TrimmedEnvelope>(val.clone()).expect("valid roundtrip"),
            env
        );
        let mut bad = val;
        bad["extra_raw_payload"] = serde_json::json!("secret");
        let err = serde_json::from_value::<TrimmedEnvelope>(bad)
            .expect_err("unknown field on TrimmedEnvelope must fail closed");
        assert!(
            err.to_string()
                .contains("unknown field `extra_raw_payload`"),
            "unexpected error: {err}"
        );
    }
}
