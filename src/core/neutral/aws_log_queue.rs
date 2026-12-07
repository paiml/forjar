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
pub struct AwsLogGroup {
    pub log_group_name: String,
    pub retention_in_days: u32,
    pub encryption: String,
    pub tags: BTreeMap<String, String>,
}

/// Rendered AWS SQS dead-letter redrive policy.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqsRedrivePolicy {
    pub dead_letter_target: String,
    pub max_receive_count: u32,
}

/// Rendered AWS SQS queue (deterministic canonical JSON).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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

/// Deterministic in-memory AWS service fake with drift and read-fault injection.
#[derive(Debug, Default)]
pub struct FakeAwsStore<T> {
    pub fail_reads: Cell<bool>,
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
    fn remove(&self, id: &str) -> bool {
        self.items.borrow_mut().remove(id).is_some()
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
        Ok(self.remove(id))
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
        Ok(self.remove(id))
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
    let s = raw.trim();
    if s.is_empty() || s.chars().any(char::is_whitespace) {
        return Err(E::InvalidResource(format!("invalid {f}")));
    }
    Ok(s.into())
}

fn range(v: u32, lo: u32, hi: u32, f: &str) -> Result<u32, E> {
    if (lo..=hi).contains(&v) {
        return Ok(v);
    }
    Err(E::InvalidResource(format!("{f} out of range")))
}

fn norm_qname(name: &str, fifo: bool) -> Result<String, E> {
    match (fifo, name.ends_with(".fifo")) {
        (true, true) | (false, false) => Ok(name.into()),
        (true, false) => Ok(format!("{name}.fifo")),
        (false, true) => Err(E::InvalidResource("standard .fifo name".into())),
    }
}

fn req_u32(v: Option<u32>, lo: u32, hi: u32, f: &str) -> Result<u32, E> {
    let val = v.ok_or_else(|| E::InvalidResource(format!("missing {f}")))?;
    range(val, lo, hi, f)
}

fn unsup(s: &Spec) -> E {
    E::UnsupportedCapability("aws".into(), s.required_capabilities()[0])
}

/// Lower a neutral [`LogSinkSpec`] to an AWS CloudWatch [`AwsLogGroup`].
pub fn lower_log_group(spec: &LogSinkSpec) -> Result<AwsLogGroup, E> {
    Ok(AwsLogGroup {
        log_group_name: req_name(spec.log_name.as_deref().unwrap_or(""), "log_name")?,
        retention_in_days: req_u32(spec.log_retention_days, 1, 365, "log_retention_days")?,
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
    let raw = req_name(q.queue_name.as_deref().unwrap_or(""), "queue_name")?;
    Ok(AwsSqsQueue {
        queue_name: norm_qname(&raw, fifo)?,
        fifo_queue: fifo,
        visibility_timeout_s: range(q.queue_ack_timeout_s.unwrap_or(30), 1, 43_200, "ack")?,
        retention_s: range(q.queue_retention_s.unwrap_or(345_600), 60, 1_209_600, "ret")?,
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
            match &r.spec {
                Spec::LogSink(s) => self.logs.put_log_group(&r.id, &lower_log_group(s)?)?,
                Spec::Queue(q) => self.sqs.put_queue(&r.id, &lower_sqs_queue(q)?)?,
                o => return Err(unsup(o)),
            }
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
        if self.logs.delete_log_group(id)? || self.sqs.delete_queue(id)? {
            return Ok(DestroyOutcome(true));
        }
        Err(E::NotFound(id.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::neutral::contract::assert_rejects_unsupported_capability;

    fn mk(id: &str, y: &str) -> Res {
        Res {
            id: id.into(),
            spec: serde_yaml_ng::from_str(y).expect(id),
        }
    }

    fn verify_lifecycle(p: &AwsLogQueueProvider, v1: &Res, v2: &Res, drift: impl FnOnce()) {
        assert_eq!(p.plan(v1).expect("p1").action, A::Create);
        let a1 = p.apply(v1).expect("a1");
        assert_eq!((a1.action, a1.writes), (A::Create, 1));
        assert_eq!(
            p.observe(&v1.id).expect("o1").expect("s1").state_hash,
            a1.state_hash
        );
        assert_eq!(p.plan(v1).expect("np").action, A::NoOp);
        assert_eq!(p.apply(v1).expect("na").writes, 0);
        let a2 = p.apply(v2).expect("a2");
        assert_eq!((a2.action, a2.writes), (A::Update, 1));
        assert_ne!(a2.state_hash, a1.state_hash);
        assert_eq!(p.plan(v2).expect("cn").action, A::NoOp);
        drift();
        assert_eq!(p.plan(v2).expect("dp").action, A::Update);
        assert_eq!(p.apply(v2).expect("fx").state_hash, a2.state_hash);
        assert_eq!(
            p.observe(&v2.id).expect("o2").expect("s2").state_hash,
            a2.state_hash
        );
        assert_eq!(p.plan(v2).expect("pn").action, A::NoOp);
        assert_eq!(p.destroy(&v2.id).expect("rm"), DestroyOutcome(true));
        assert!(p.observe(&v2.id).expect("ab").is_none());
        assert!(matches!(p.destroy(&v2.id), Err(E::NotFound(_))));
    }

    #[test]
    fn log_group_full_lifecycle() {
        let p = AwsLogQueueProvider::fake();
        assert_eq!(p.name(), "aws");
        let v1 = mk("lg", "type: log_sink\nlog_name: a\nlog_retention_days: 30");
        let v2 = mk("lg", "type: log_sink\nlog_name: a\nlog_retention_days: 90");
        let r1 = p.render(&v1).expect("r1");
        assert_eq!(r1[0].kind, "log_group");
        assert_eq!(r1[0].body["retention_in_days"], 30);
        verify_lifecycle(&p, &v1, &v2, || {
            assert_eq!(p.logs.writes.get(), 2);
            p.logs.inject_drift("lg", Default::default()).expect("dr");
        });
    }

    #[test]
    fn sqs_standard_and_fifo_dlq_lifecycle() {
        let p = AwsLogQueueProvider::fake();
        let s1 = mk("s", "type: queue\nqueue_name: j\nqueue_ack_timeout_s: 60");
        let s2 = mk("s", "type: queue\nqueue_name: j\nqueue_ack_timeout_s: 120");
        verify_lifecycle(&p, &s1, &s2, || {
            p.sqs.inject_drift("s", Default::default()).expect("sd");
        });
        let f1 = mk("ag", "type: queue\nqueue_name: ag\nqueue_ordered: true\nqueue_dedup: message_id\nqueue_ack_timeout_s: 180\nqueue_dead_letter: ag-dlq\nqueue_max_deliveries: 5");
        let f2 = mk("ag", "type: queue\nqueue_name: ag.fifo\nqueue_ordered: true\nqueue_ack_timeout_s: 240\nqueue_dead_letter: ag-dlq.fifo\nqueue_max_deliveries: 8");
        let r1 = p.render(&f1).expect("rf");
        assert_eq!(r1[0].body["queue_name"], "ag.fifo");
        let rp = &r1[0].body["redrive_policy"];
        assert_eq!(rp["dead_letter_target"], "ag-dlq.fifo");
        assert_eq!(rp["max_receive_count"], 5);
        let h1 = canonical_hash(&r1).expect("h1");
        assert_eq!(h1, canonical_hash(&p.render(&f1).expect("r2")).expect("h2"));
        verify_lifecycle(&p, &f1, &f2, || {
            p.sqs.inject_drift("ag", Default::default()).expect("fd");
        });
    }

    #[test]
    fn refusals_and_read_errors() {
        let p = AwsLogQueueProvider::fake();
        let fn_r = mk("rx", "type: function");
        assert_rejects_unsupported_capability(&p, &fn_r, C::Function).expect("fn");
        let log_bad = [
            ("", "type: log_sink\nlog_name: a\nlog_retention_days: 30"),
            ("l1", "type: log_sink\nlog_name: ''\nlog_retention_days: 30"),
            ("l2", "type: log_sink\nlog_name: a"),
            ("l3", "type: log_sink\nlog_name: a\nlog_retention_days: 0"),
            ("l4", "type: log_sink\nlog_name: a\nlog_retention_days: 366"),
            ("q1", "type: queue\nqueue_name: 'a b'"),
            ("q2", "type: queue\nqueue_name: s.fifo"),
        ];
        for (id, y) in log_bad {
            assert!(matches!(p.plan(&mk(id, y)), Err(E::InvalidResource(_))));
        }
        let q_bad = [
            "queue_ack_timeout_s: 0",
            "queue_ack_timeout_s: 43201",
            "queue_retention_s: 59",
            "queue_long_poll_s: 21",
            "queue_dead_letter: d",
            "queue_max_deliveries: 3",
            "queue_is_dead_letter: true\nqueue_dead_letter: d",
        ];
        for extra in q_bad {
            let r = mk("q", &format!("type: queue\nqueue_name: q\n{extra}"));
            assert!(matches!(p.plan(&r), Err(E::InvalidResource(_))));
        }
        p.logs.fail_reads.set(true);
        assert!(matches!(p.observe("lg"), Err(E::Backend(_))));
        p.logs.fail_reads.set(false);
        p.sqs.fail_reads.set(true);
        assert!(matches!(p.observe("ag"), Err(E::Backend(_))));
        let (g, q) = (AwsLogGroup::default(), AwsSqsQueue::default());
        assert!(matches!(p.logs.inject_drift("x", g), Err(E::NotFound(_))));
        assert!(matches!(p.sqs.inject_drift("x", q), Err(E::NotFound(_))));
    }
}
