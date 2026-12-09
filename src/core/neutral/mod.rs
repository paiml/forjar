//! FJ-SERVERLESS-001 W02: neutral `Provider` trait, capabilities, expansion, and `FakeProvider`.

pub mod aws_iam_role;
pub mod aws_lambda_adapter;
pub mod aws_log_queue;
pub mod aws_sfn;
pub mod canary_andon;
pub mod contract;
pub mod contract_gate;
pub mod contracts_c01_c05;
pub mod contracts_c06_c13;
pub mod contracts_c14_c18;
pub mod event_fixtures;
pub mod local_queue;
pub mod local_runtime;
pub mod local_workflow;
pub mod model_github;
pub mod model_github_ops;
pub mod mq_batch_builder;
pub mod mq_bisect;
pub mod mq_gate_bundle;
pub mod mq_identity_drift;
pub mod mq_journal_rebuild;
pub mod mq_manifest;
pub mod mq_monitors_canary;
pub mod mq_rollout_gate;
pub mod mq_spec;
pub mod mq_speculation;
pub mod mq_state;
pub mod mq_state_types;
pub mod mq_throughput;
pub mod mq_train_workflow;
pub mod redelivery;
pub mod rollback;
pub mod scaffold;
pub mod sdk_adapter;
pub mod seam;
pub mod shadow_compare;
pub mod trace_context;
pub mod webhook_pipeline;
pub mod workflow_model;

use crate::core::error::ForjarError;
use crate::core::types::neutral_types::*;
use crate::core::types::{PlanAction, ResourceType};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;

/// Feature a provider must advertise to render a neutral resource (spec §1.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Function,
    PublicEndpoint,
    Queue,
    OrderedQueue,
    Workflow,
    DurableWorkflow,
    ServiceIdentity,
    LogSink,
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

/// Typed declaration of one provider-neutral resource (W01).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NeutralSpec {
    Function(FunctionSpec),
    Queue(QueueSpec),
    Workflow(WorkflowSpec),
    ServiceIdentity(ServiceIdentitySpec),
    LogSink(LogSinkSpec),
}

fn is_public(f: &FunctionSpec) -> bool {
    f.fn_endpoint
        .as_ref()
        .is_some_and(|e| e.public == Some(true))
}

impl NeutralSpec {
    /// Required capabilities; element 0 is always the base resource kind.
    pub fn required_capabilities(&self) -> Vec<Capability> {
        use Capability::*;
        let (b, e) = match self {
            Self::Function(f) => (Function, is_public(f).then_some(PublicEndpoint)),
            Self::Queue(q) => (
                Queue,
                q.queue_ordered.unwrap_or(false).then_some(OrderedQueue),
            ),
            Self::Workflow(w) => {
                let dur = w.wf_class.as_deref() == Some("durable");
                (Workflow, dur.then_some(DurableWorkflow))
            }
            Self::ServiceIdentity(_) => (ServiceIdentity, None),
            Self::LogSink(_) => (LogSink, None),
        };
        [Some(b), e].into_iter().flatten().collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NeutralResource {
    pub id: String,
    pub spec: NeutralSpec,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderedResource {
    pub kind: String,
    pub id: String,
    pub body: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedState {
    pub state_hash: String,
    pub attributes: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderPlan {
    pub action: PlanAction,
    pub rendered: Vec<RenderedResource>,
    pub desired_hash: String,
    pub observed_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyOutcome {
    pub action: PlanAction,
    pub state_hash: String,
    pub writes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DestroyOutcome(pub bool);

/// Typed provider failure taxonomy (never an untyped `String`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    UnsupportedCapability(String, Capability),
    UnsupportedResourceType(ResourceType),
    DuplicateProvider(String),
    UnknownProvider(String),
    NoMatchingProvider(Vec<Capability>),
    InvalidResource(String),
    NotFound(String),
    Backend(String),
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedCapability(p, c) => write!(f, "provider '{p}' lacks capability '{c}'"),
            Self::UnsupportedResourceType(rt) => {
                write!(f, "resource type '{rt}' is not a neutral provider resource")
            }
            Self::DuplicateProvider(p) => write!(f, "provider '{p}' is already registered"),
            Self::UnknownProvider(p) => write!(f, "provider '{p}' is not registered"),
            Self::NoMatchingProvider(caps) => {
                let list = caps
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                write!(f, "no registered provider supports capabilities [{list}]")
            }
            Self::InvalidResource(m) => write!(f, "invalid resource: {m}"),
            Self::NotFound(id) => write!(f, "resource '{id}' not found"),
            Self::Backend(d) => write!(f, "provider backend failed: {d}"),
        }
    }
}

impl std::error::Error for ProviderError {}

impl From<ProviderError> for ForjarError {
    fn from(err: ProviderError) -> Self {
        match &err {
            ProviderError::Backend(_) => ForjarError::connection(err.to_string()),
            _ => ForjarError::validation(err.to_string()),
        }
    }
}

/// Provider-neutral contract implemented by `aws`, `local`, `k8s`, `gcp`, and fakes.
pub trait Provider {
    fn name(&self) -> &str;
    fn supports(&self, cap: Capability) -> bool;
    fn render(&self, r: &NeutralResource) -> Result<Vec<RenderedResource>, ProviderError>;
    fn observe(&self, id: &str) -> Result<Option<ObservedState>, ProviderError>;
    fn plan(&self, r: &NeutralResource) -> Result<ProviderPlan, ProviderError> {
        let rendered = self.render(r)?;
        let desired_hash = canonical_hash(&rendered)?;
        let observed_hash = self.observe(&r.id)?.map(|s| s.state_hash);
        let action = match observed_hash.as_deref() {
            None => PlanAction::Create,
            Some(h) if h == desired_hash => PlanAction::NoOp,
            Some(_) => PlanAction::Update,
        };
        Ok(ProviderPlan {
            action,
            rendered,
            desired_hash,
            observed_hash,
        })
    }
    fn apply(&self, r: &NeutralResource) -> Result<ApplyOutcome, ProviderError>;
    fn destroy(&self, id: &str) -> Result<DestroyOutcome, ProviderError>;
}

fn require_id(id: &str) -> Result<(), ProviderError> {
    if id.trim().is_empty() {
        return Err(ProviderError::InvalidResource("empty id".into()));
    }
    Ok(())
}

/// Validate resource id and verify `p` supports every required capability.
pub fn validate_resource(p: &dyn Provider, r: &NeutralResource) -> Result<(), ProviderError> {
    require_id(&r.id)?;
    for cap in r.spec.required_capabilities() {
        if !p.supports(cap) {
            return Err(ProviderError::UnsupportedCapability(p.name().into(), cap));
        }
    }
    Ok(())
}

/// Deterministic BLAKE3 hex hash over canonical (e.g., `BTreeMap`-keyed) serializable values.
pub fn canonical_hash<T: Serialize + ?Sized>(v: &T) -> Result<String, ProviderError> {
    let bytes = serde_json::to_vec(v).map_err(|e| ProviderError::Backend(e.to_string()))?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

fn to_json<T: Serialize>(v: &T) -> Result<serde_json::Value, ProviderError> {
    serde_json::to_value(v).map_err(|e| ProviderError::Backend(e.to_string()))
}

fn art(kind: &str, id: String, v: &impl Serialize) -> Result<RenderedResource, ProviderError> {
    Ok(RenderedResource {
        kind: kind.into(),
        id,
        body: to_json(v)?,
    })
}

/// Deterministic in-memory `FakeProvider` with capability filtering and drift/fault injection.
#[derive(Debug, Default)]
pub struct FakeProvider {
    pub denied: Vec<Capability>,
    pub fail_reads: Cell<bool>,
    state: RefCell<BTreeMap<String, ObservedState>>,
}

impl FakeProvider {
    pub fn inject_drift(&self, id: &str, attrs: serde_json::Value) -> Result<(), ProviderError> {
        let mut s = self.state.borrow_mut();
        let Some(e) = s.get_mut(id) else {
            return Err(ProviderError::NotFound(id.into()));
        };
        e.state_hash = canonical_hash(&attrs)?;
        e.attributes = attrs;
        Ok(())
    }
}

impl Provider for FakeProvider {
    fn name(&self) -> &str {
        "fake"
    }
    fn supports(&self, cap: Capability) -> bool {
        !self.denied.contains(&cap)
    }

    fn render(&self, r: &NeutralResource) -> Result<Vec<RenderedResource>, ProviderError> {
        validate_resource(self, r)?;
        let kind = format!("fake_{}", r.spec.required_capabilities()[0]);
        let mut out = vec![art(&kind, r.id.clone(), &r.spec)?];
        if let NeutralSpec::Function(f) = &r.spec {
            if is_public(f) {
                let ep_id = format!("{}-endpoint", r.id);
                out.push(art("fake_endpoint", ep_id, &f.fn_endpoint)?);
            }
        }
        Ok(out)
    }

    fn observe(&self, id: &str) -> Result<Option<ObservedState>, ProviderError> {
        require_id(id)?;
        if self.fail_reads.get() {
            return Err(ProviderError::Backend("read failure".into()));
        }
        Ok(self.state.borrow().get(id).cloned())
    }

    fn apply(&self, r: &NeutralResource) -> Result<ApplyOutcome, ProviderError> {
        let p = self.plan(r)?;
        let mut writes = 0;
        if p.action != PlanAction::NoOp {
            let obs = ObservedState {
                state_hash: p.desired_hash.clone(),
                attributes: to_json(&p.rendered)?,
            };
            self.state.borrow_mut().insert(r.id.clone(), obs);
            writes = p.rendered.len();
        }
        Ok(ApplyOutcome {
            action: p.action,
            state_hash: p.desired_hash,
            writes,
        })
    }

    fn destroy(&self, id: &str) -> Result<DestroyOutcome, ProviderError> {
        require_id(id)?;
        if self.state.borrow_mut().remove(id).is_none() {
            return Err(ProviderError::NotFound(id.into()));
        }
        Ok(DestroyOutcome(true))
    }
}

#[cfg(test)]
#[path = "mod_strict_tests.rs"]
mod strict_tests;
