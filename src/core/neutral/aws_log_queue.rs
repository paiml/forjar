//! FJ-SERVERLESS-001 W04: fake-backed AWS `log_group` and `sqs_queue` provider.

use super::{
    canonical_hash, validate_resource, ApplyOutcome, Capability as C, DestroyOutcome,
    NeutralResource as Res, NeutralSpec as Spec, ObservedState, Provider, ProviderError as E,
    RenderedResource,
};
use crate::core::types::neutral_types::{LogSinkSpec, QueueSpec};
use crate::core::types::PlanAction as A;
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

/// Rendered AWS CloudWatch Logs group (deterministic canonical JSON).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AwsLogGroup {
    pub log_group_name: String,
    pub retention_in_days: u32,
    pub encryption: String,
    pub tags: BTreeMap<String, String>,
}

/// Rendered AWS SQS dead-letter redrive policy.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SqsRedrivePolicy {
    pub dead_letter_target: String,
    pub max_receive_count: u32,
}

/// Rendered AWS SQS queue (deterministic canonical JSON).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AwsSqsQueue {
    pub queue_name: String,
    pub fifo_queue: bool,
    pub visibility_timeout_s: u32,
    pub retention_s: u32,
    pub receive_wait_time_s: u32,
    pub sse_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deduplication: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redrive_policy: Option<SqsRedrivePolicy>,
    pub is_dead_letter: bool,
}

/// CloudWatch Logs API seam (fakes now, SDK adapter in W06).
pub trait LogsApi {
    fn describe_log_group(&self, id: &str) -> Result<Option<AwsLogGroup>, E>;
    fn put_log_group(&self, id: &str, group: &AwsLogGroup) -> Result<(), E>;
    fn delete_log_group(&self, id: &str) -> Result<bool, E>;
}

/// SQS API seam (fakes now, SDK adapter in W06).
pub trait SqsApi {
    fn describe_queue(&self, id: &str) -> Result<Option<AwsSqsQueue>, E>;
    fn put_queue(&self, id: &str, queue: &AwsSqsQueue) -> Result<(), E>;
    fn delete_queue(&self, id: &str) -> Result<bool, E>;
}

/// Deterministic in-memory AWS service fake with drift, read, and delete fault injection.
#[derive(Debug, Default)]
pub struct FakeAwsStore<T> {
    pub fail_reads: Cell<bool>,
    pub fail_deletes: Cell<bool>,
    pub writes: Cell<usize>,
    items: RefCell<BTreeMap<String, T>>,
}

impl<T: Clone> FakeAwsStore<T> {
    pub fn inject_drift(&self, id: &str, val: T) -> Result<(), E> {
        let mut m = self.items.borrow_mut();
        if !m.contains_key(id) {
            return Err(E::NotFound(id.into()));
        }
        m.insert(id.into(), val);
        Ok(())
    }
    fn get(&self, id: &str, svc: &str) -> Result<Option<T>, E> {
        if self.fail_reads.get() {
            return Err(E::Backend(format!("{svc} read failure")));
        }
        Ok(self.items.borrow().get(id).cloned())
    }
    fn put(&self, id: &str, val: &T) {
        self.items.borrow_mut().insert(id.into(), val.clone());
        self.writes.set(self.writes.get() + 1);
    }
    fn remove(&self, id: &str, svc: &str) -> Result<bool, E> {
        if self.fail_deletes.get() {
            return Err(E::Backend(format!("{svc} delete failure")));
        }
        Ok(self.items.borrow_mut().remove(id).is_some())
    }
}

pub type FakeLogsClient = FakeAwsStore<AwsLogGroup>;
pub type FakeSqsClient = FakeAwsStore<AwsSqsQueue>;

impl LogsApi for FakeLogsClient {
    fn describe_log_group(&self, id: &str) -> Result<Option<AwsLogGroup>, E> {
        self.get(id, "logs")
    }
    fn put_log_group(&self, id: &str, g: &AwsLogGroup) -> Result<(), E> {
        self.put(id, g);
        Ok(())
    }
    fn delete_log_group(&self, id: &str) -> Result<bool, E> {
        self.remove(id, "logs")
    }
}

impl SqsApi for FakeSqsClient {
    fn describe_queue(&self, id: &str) -> Result<Option<AwsSqsQueue>, E> {
        self.get(id, "sqs")
    }
    fn put_queue(&self, id: &str, q: &AwsSqsQueue) -> Result<(), E> {
        self.put(id, q);
        Ok(())
    }
    fn delete_queue(&self, id: &str) -> Result<bool, E> {
        self.remove(id, "sqs")
    }
}

/// AWS provider for `log_sink` -> `log_group` and `queue` -> `sqs_queue`.
#[derive(Debug, Default)]
pub struct AwsLogQueueProvider<L = FakeLogsClient, S = FakeSqsClient> {
    pub logs: L,
    pub sqs: S,
}

impl AwsLogQueueProvider<FakeLogsClient, FakeSqsClient> {
    pub fn fake() -> Self {
        Self::default()
    }
}

fn req_name(raw: &str, f: &str) -> Result<String, E> {
    if raw.is_empty() || raw.chars().any(char::is_whitespace) {
        return Err(E::InvalidResource(format!("invalid {f}")));
    }
    Ok(raw.into())
}

fn range(v: u32, lo: u32, hi: u32, f: &str) -> Result<u32, E> {
    if (lo..=hi).contains(&v) {
        return Ok(v);
    }
    Err(E::InvalidResource(format!("{f} out of range")))
}

fn validate_log_name(raw: &str) -> Result<String, E> {
    let s = req_name(raw, "log_name")?;
    let ok = s.len() <= 512
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'/' | b'#'));
    if !ok {
        return Err(E::InvalidResource("invalid log_name".into()));
    }
    Ok(s)
}

fn norm_qname(name: &str, fifo: bool) -> Result<String, E> {
    let full = match (fifo, name.ends_with(".fifo")) {
        (true, true) | (false, false) => name.to_string(),
        (true, false) => format!("{name}.fifo"),
        (false, true) => return Err(E::InvalidResource("standard .fifo name".into())),
    };
    let base = full.strip_suffix(".fifo").unwrap_or(&full);
    let ok = !base.is_empty()
        && full.len() <= 80
        && base
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    if !ok {
        return Err(E::InvalidResource("invalid queue_name".into()));
    }
    Ok(full)
}

fn req_u32(v: Option<u32>, lo: u32, hi: u32, f: &str) -> Result<u32, E> {
    let val = v.ok_or_else(|| E::InvalidResource(format!("missing {f}")))?;
    range(val, lo, hi, f)
}

fn unsup(s: &Spec) -> E {
    let cap = s
        .required_capabilities()
        .first()
        .copied()
        .unwrap_or(C::Queue);
    E::UnsupportedCapability("aws".into(), cap)
}

/// Allowed AWS CloudWatch Logs retention values (in days).
const CW_RETENTION_DAYS: &[u32] = &[
    1, 3, 5, 7, 14, 30, 60, 90, 120, 150, 180, 365, 400, 545, 731, 1096, 1827, 2192, 2557, 2922,
    3288, 3653,
];

fn validate_retention(v: Option<u32>) -> Result<u32, E> {
    let d = v.ok_or_else(|| E::InvalidResource("missing log_retention_days".into()))?;
    if CW_RETENTION_DAYS.contains(&d) {
        return Ok(d);
    }
    Err(E::InvalidResource(format!(
        "log_retention_days {d} is not an allowed CloudWatch retention value"
    )))
}

/// Lower a neutral [`LogSinkSpec`] to an AWS CloudWatch [`AwsLogGroup`].
pub fn lower_log_group(spec: &LogSinkSpec) -> Result<AwsLogGroup, E> {
    Ok(AwsLogGroup {
        log_group_name: validate_log_name(spec.log_name.as_deref().unwrap_or(""))?,
        retention_in_days: validate_retention(spec.log_retention_days)?,
        encryption: "aws:kms".into(),
        tags: BTreeMap::from([("managed_by".into(), "forjar".into())]),
    })
}

fn lower_redrive(q: &QueueSpec, fifo: bool) -> Result<Option<SqsRedrivePolicy>, E> {
    if q.queue_is_dead_letter.unwrap_or(false) && q.queue_dead_letter.is_some() {
        return Err(E::InvalidResource("dlq with dlq".into()));
    }
    let Some(dlq) = q.queue_dead_letter.as_deref() else {
        if q.queue_max_deliveries.is_some() {
            return Err(E::InvalidResource("max without dlq".into()));
        }
        return Ok(None);
    };
    let target = norm_qname(&req_name(dlq, "queue_dead_letter")?, fifo)?;
    let max_receive_count = req_u32(q.queue_max_deliveries, 1, 1000, "queue_max_deliveries")?;
    Ok(Some(SqsRedrivePolicy {
        dead_letter_target: target,
        max_receive_count,
    }))
}

/// Lower a neutral [`QueueSpec`] to an AWS SQS [`AwsSqsQueue`].
pub fn lower_sqs_queue(q: &QueueSpec) -> Result<AwsSqsQueue, E> {
    let fifo = q.queue_ordered.unwrap_or(false);
    if !fifo && q.queue_dedup.is_some() {
        return Err(E::InvalidResource(
            "queue_dedup requires queue_ordered: true".into(),
        ));
    }
    let raw = req_name(q.queue_name.as_deref().unwrap_or(""), "queue_name")?;
    Ok(AwsSqsQueue {
        queue_name: norm_qname(&raw, fifo)?,
        fifo_queue: fifo,
        // AWS SQS VisibilityTimeout allows 0..=43_200 seconds; default 30s.
        visibility_timeout_s: range(q.queue_ack_timeout_s.unwrap_or(30), 0, 43_200, "ack")?,
        retention_s: range(q.queue_retention_s.unwrap_or(345_600), 60, 1_209_600, "ret")?,
        // FJ-SERVERLESS-001 defaults long polling to 20s (max SQS ReceiveMessageWaitTimeSeconds).
        receive_wait_time_s: range(q.queue_long_poll_s.unwrap_or(20), 0, 20, "long_poll")?,
        sse_enabled: q.queue_encrypted.unwrap_or(true),
        deduplication: q.queue_dedup.clone(),
        redrive_policy: lower_redrive(q, fifo)?,
        is_dead_letter: q.queue_is_dead_letter.unwrap_or(false),
    })
}

fn item<T: Serialize>(kind: &str, id: &str, b: &T) -> Result<RenderedResource, E> {
    let body = serde_json::to_value(b).map_err(|e| E::Backend(e.to_string()))?;
    Ok(RenderedResource {
        kind: kind.into(),
        id: id.into(),
        body,
    })
}

fn mk_obs<T: Serialize>(kind: &str, id: &str, b: &T) -> Result<ObservedState, E> {
    let r = vec![item(kind, id, b)?];
    let attributes = serde_json::to_value(&r).map_err(|e| E::Backend(e.to_string()))?;
    Ok(ObservedState {
        state_hash: canonical_hash(&r)?,
        attributes,
    })
}

impl<L: LogsApi, S: SqsApi> AwsLogQueueProvider<L, S> {
    fn put_log_checked(&self, id: &str, s: &LogSinkSpec) -> Result<(), E> {
        if self.sqs.describe_queue(id)?.is_some() {
            return Err(E::InvalidResource(format!(
                "id '{id}' kind conflict: exists as sqs_queue, cannot apply log_sink"
            )));
        }
        self.logs.put_log_group(id, &lower_log_group(s)?)
    }

    fn put_queue_checked(&self, id: &str, q: &QueueSpec) -> Result<(), E> {
        if self.logs.describe_log_group(id)?.is_some() {
            return Err(E::InvalidResource(format!(
                "id '{id}' kind conflict: exists as log_group, cannot apply queue"
            )));
        }
        self.sqs.put_queue(id, &lower_sqs_queue(q)?)
    }

    fn put_resource(&self, r: &Res) -> Result<(), E> {
        match &r.spec {
            Spec::LogSink(s) => self.put_log_checked(&r.id, s),
            Spec::Queue(q) => self.put_queue_checked(&r.id, q),
            o => Err(unsup(o)),
        }
    }
}

impl<L: LogsApi, S: SqsApi> Provider for AwsLogQueueProvider<L, S> {
    fn name(&self) -> &str {
        "aws"
    }
    fn supports(&self, cap: C) -> bool {
        matches!(cap, C::LogSink | C::Queue | C::OrderedQueue)
    }
    fn render(&self, r: &Res) -> Result<Vec<RenderedResource>, E> {
        validate_resource(self, r)?;
        match &r.spec {
            Spec::LogSink(s) => Ok(vec![item("log_group", &r.id, &lower_log_group(s)?)?]),
            Spec::Queue(q) => Ok(vec![item("sqs_queue", &r.id, &lower_sqs_queue(q)?)?]),
            o => Err(unsup(o)),
        }
    }
    fn observe(&self, id: &str) -> Result<Option<ObservedState>, E> {
        req_name(id, "id")?;
        if let Some(g) = self.logs.describe_log_group(id)? {
            return Ok(Some(mk_obs("log_group", id, &g)?));
        }
        if let Some(q) = self.sqs.describe_queue(id)? {
            return Ok(Some(mk_obs("sqs_queue", id, &q)?));
        }
        Ok(None)
    }
    fn apply(&self, r: &Res) -> Result<ApplyOutcome, E> {
        let p = self.plan(r)?;
        let mut writes = 0;
        if p.action != A::NoOp {
            self.put_resource(r)?;
            writes = p.rendered.len();
        }
        Ok(ApplyOutcome {
            action: p.action,
            state_hash: p.desired_hash,
            writes,
        })
    }
    fn destroy(&self, id: &str) -> Result<DestroyOutcome, E> {
        req_name(id, "id")?;
        let r_log = self.logs.delete_log_group(id);
        let r_q = self.sqs.delete_queue(id);
        let d_log = r_log?;
        let d_q = r_q?;
        if d_log || d_q {
            return Ok(DestroyOutcome(true));
        }
        Err(E::NotFound(id.into()))
    }
}

#[cfg(test)]
#[path = "aws_log_queue_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "aws_log_queue_strict_tests.rs"]
mod strict_tests;
