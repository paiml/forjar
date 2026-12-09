//! FJ-SERVERLESS-001 W14: ASL renderer, `SfnApi`, pointer-last apply, and fake.

use super::workflow_model::{
    validate_workflow_model, ModelStep, ModelStepKind as K, WorkflowModel, WorkflowModelError,
};
use crate::core::types::PlanAction;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Typed error taxonomy for Step Functions rendering and apply operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SfnError {
    InvalidWorkflow(String),
    NotFound(String),
    ImmutableTypeChange { existing: String, desired: String },
    ApiError(String),
    CheckFailed(String),
    Serialization(String),
}
impl fmt::Display for SfnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWorkflow(m) => write!(f, "invalid workflow: {m}"),
            Self::NotFound(id) => write!(f, "sfn resource '{id}' not found"),
            Self::ImmutableTypeChange { existing, desired } => {
                write!(f, "cannot change machine_type from {existing} to {desired}")
            }
            Self::ApiError(m) => write!(f, "sfn api error: {m}"),
            Self::CheckFailed(m) => write!(f, "pre-promotion check failed: {m}"),
            Self::Serialization(m) => write!(f, "asl serialization error: {m}"),
        }
    }
}
impl std::error::Error for SfnError {}
impl From<WorkflowModelError> for SfnError {
    fn from(e: WorkflowModelError) -> Self {
        Self::InvalidWorkflow(e.to_string())
    }
}
pub type SfnResult<T> = Result<T, SfnError>;

/// AWS Step Functions state machine metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SfnStateMachine {
    pub name: String,
    pub arn: String,
    pub role_arn: String,
    pub machine_type: String,
    pub definition: String,
    pub definition_hash: String,
}
/// Immutable published Step Functions state machine version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SfnVersion {
    pub state_machine_arn: String,
    pub version: u32,
    pub version_arn: String,
    pub definition_hash: String,
}
/// Mutable Step Functions alias pointing to a published version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SfnAlias {
    pub name: String,
    pub alias_arn: String,
    pub version: u32,
    pub version_arn: String,
    pub definition_hash: String,
}
/// Outcome of a pointer-last Step Functions apply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SfnApplyResult {
    pub action: PlanAction,
    pub state_machine_arn: String,
    pub version: u32,
    pub alias_arn: String,
    pub definition_hash: String,
    pub writes: usize,
}

type Obj = BTreeMap<String, Value>;
fn to_val<T: Serialize>(v: &T) -> SfnResult<Value> {
    serde_json::to_value(v).map_err(|e| SfnError::Serialization(e.to_string()))
}
fn obj(pairs: &[(&str, Value)]) -> Obj {
    pairs
        .iter()
        .map(|(k, v)| ((*k).into(), v.clone()))
        .collect()
}

fn machine_type_for(wf_class: &str) -> SfnResult<&'static str> {
    match wf_class {
        "durable" => Ok("STANDARD"),
        "short" => Ok("EXPRESS"),
        other => Err(SfnError::InvalidWorkflow(format!(
            "unknown wf_class '{other}'"
        ))),
    }
}

fn compute_hash(mtype: &str, role: &str, def: &str) -> String {
    blake3::hash(format!("{mtype}\0{role}\0{def}").as_bytes())
        .to_hex()
        .to_string()
}

fn collect_branch_owned(wf: &WorkflowModel) -> SfnResult<BTreeSet<&str>> {
    let mut owned = BTreeSet::new();
    for s in wf.steps.values() {
        if K::parse(&s.kind) == Some(K::Parallel) {
            for b in &s.branches {
                if !owned.insert(b.as_str()) {
                    return Err(SfnError::InvalidWorkflow(format!(
                        "parallel branch '{b}' claimed more than once"
                    )));
                }
            }
        }
    }
    Ok(owned)
}

fn check_inbound(wf: &WorkflowModel, owned: &BTreeSet<&str>) -> SfnResult<()> {
    let jumps = wf.steps.values().flat_map(|s| {
        let choice = (K::parse(&s.kind) == Some(K::Choice)).then_some(&s.branches);
        s.next
            .as_deref()
            .into_iter()
            .chain(s.catch.as_deref())
            .chain(choice.into_iter().flatten().map(String::as_str))
    });
    if let Some(t) = std::iter::once(wf.start.as_str())
        .chain(jumps)
        .find(|t| owned.contains(t))
    {
        return Err(SfnError::InvalidWorkflow(format!(
            "'{t}' is owned by a parallel branch and cannot be targeted from root"
        )));
    }
    Ok(())
}

/// Render a validated [`WorkflowModel`] into canonical AWS Step Functions ASL JSON.
pub fn render_asl(workflow: &WorkflowModel) -> SfnResult<Value> {
    validate_workflow_model(workflow)?;
    let mtype = machine_type_for(&workflow.wf_class)?;
    let branch_owned = collect_branch_owned(workflow)?;
    check_inbound(workflow, &branch_owned)?;
    let mut states = Obj::new();
    for (name, step) in &workflow.steps {
        if branch_owned.contains(name.as_str()) {
            continue;
        }
        states.insert(
            name.clone(),
            render_step(name, step, &workflow.steps, mtype, false)?,
        );
    }
    to_val(&obj(&[
        ("Comment", json!(format!("forjar: {}", workflow.name))),
        ("StartAt", json!(workflow.start)),
        ("States", to_val(&states)?),
        ("TimeoutSeconds", json!(workflow.wf_timeout_s)),
    ]))
}

fn render_step(
    name: &str,
    step: &ModelStep,
    all: &BTreeMap<String, ModelStep>,
    mtype: &str,
    in_branch: bool,
) -> SfnResult<Value> {
    let kind = K::parse(&step.kind)
        .ok_or_else(|| SfnError::InvalidWorkflow(format!("unsupported kind '{}'", step.kind)))?;
    let has_policy = step.retry_max.is_some() || step.catch.is_some();
    if matches!(kind, K::Wait | K::Pass | K::Choice) && has_policy {
        return Err(SfnError::InvalidWorkflow(format!(
            "step '{name}' ({}) does not support retry_max/catch",
            step.kind
        )));
    }
    if matches!(kind, K::Pass | K::Choice | K::Parallel) && step.timeout_s.is_some() {
        return Err(SfnError::InvalidWorkflow(format!(
            "step '{name}' ({}) does not support timeout_s",
            step.kind
        )));
    }
    let mut s = match kind {
        K::Task | K::Callback => task_obj(name, step, kind == K::Callback, mtype)?,
        K::Wait => wait_obj(name, step)?,
        K::Choice => return choice_obj(step),
        K::Parallel => parallel_obj(name, step, all, mtype)?,
        K::Pass => obj(&[("Type", json!("Pass"))]),
    };
    let (k, v) = if in_branch {
        ("End", json!(true))
    } else {
        step.next
            .as_deref()
            .map_or(("End", json!(true)), |n| ("Next", json!(n)))
    };
    s.insert(k.into(), v);
    to_val(&s)
}

fn wait_obj(name: &str, step: &ModelStep) -> SfnResult<Obj> {
    let secs = step
        .timeout_s
        .filter(|&v| v > 0)
        .ok_or_else(|| SfnError::InvalidWorkflow(format!("wait '{name}' missing timeout_s")))?;
    Ok(obj(&[("Type", json!("Wait")), ("Seconds", json!(secs))]))
}

fn choice_obj(step: &ModelStep) -> SfnResult<Value> {
    let ch: Vec<Value> = step
        .branches
        .iter()
        .map(|b| json!({"Next": b, "StringEquals": b, "Variable": "$.branch"}))
        .collect();
    let mut c = obj(&[("Type", json!("Choice")), ("Choices", Value::Array(ch))]);
    if let Some(d) = &step.next {
        c.insert("Default".into(), json!(d));
    }
    to_val(&c)
}

fn parallel_obj(
    parent: &str,
    step: &ModelStep,
    all: &BTreeMap<String, ModelStep>,
    mtype: &str,
) -> SfnResult<Obj> {
    let mut branches = Vec::with_capacity(step.branches.len());
    for b in &step.branches {
        let target = all
            .get(b)
            .ok_or_else(|| SfnError::InvalidWorkflow(format!("missing branch '{b}'")))?;
        let bad_next = target
            .next
            .as_deref()
            .is_some_and(|n| Some(n) != step.next.as_deref());
        let bad_kind = matches!(K::parse(&target.kind), Some(K::Choice | K::Parallel));
        if bad_next || target.catch.is_some() || bad_kind {
            return Err(SfnError::InvalidWorkflow(format!(
                "parallel branch '{b}' must be a single non-branching leaf step"
            )));
        }
        let scoped = format!("{parent}::{b}");
        let body = render_step(b, target, all, mtype, true)?;
        let mut st = Obj::new();
        st.insert(scoped.clone(), body);
        branches.push(to_val(&obj(&[
            ("StartAt", json!(scoped)),
            ("States", to_val(&st)?),
        ]))?);
    }
    let mut p = obj(&[
        ("Type", json!("Parallel")),
        ("Branches", Value::Array(branches)),
    ]);
    attach_policy(step, &mut p);
    Ok(p)
}

fn task_obj(name: &str, step: &ModelStep, cb: bool, mtype: &str) -> SfnResult<Obj> {
    if cb && mtype != "STANDARD" {
        return Err(SfnError::InvalidWorkflow(format!(
            "callback '{name}' requires durable/STANDARD"
        )));
    }
    let res = if cb {
        "arn:aws:states:::lambda:invoke.waitForTaskToken"
    } else {
        "arn:aws:states:::lambda:invoke"
    };
    let params = if cb {
        json!({"FunctionName": name, "Payload": {"TaskToken.$": "$$.Task.Token", "input.$": "$"}})
    } else {
        json!({"FunctionName": name, "Payload.$": "$"})
    };
    let mut s = obj(&[
        ("Type", json!("Task")),
        ("Resource", json!(res)),
        ("Parameters", params),
    ]);
    if !cb {
        s.insert("OutputPath".into(), json!("$.Payload"));
    }
    if let Some(t) = step.timeout_s {
        if t == 0 {
            return Err(SfnError::InvalidWorkflow(format!(
                "task '{name}' timeout_s must be > 0"
            )));
        }
        s.insert("TimeoutSeconds".into(), json!(t));
    }
    attach_policy(step, &mut s);
    Ok(s)
}

fn attach_policy(step: &ModelStep, s: &mut Obj) {
    if let Some(m) = step.retry_max {
        let r = json!([{"BackoffRate": 2.0, "ErrorEquals": ["States.ALL"], "IntervalSeconds": 2, "MaxAttempts": m}]);
        s.insert("Retry".into(), r);
    }
    if let Some(t) = &step.catch {
        s.insert(
            "Catch".into(),
            json!([{"ErrorEquals": ["States.ALL"], "Next": t}]),
        );
    }
}

/// AWS Step Functions API seam (fake-backed in tests).
pub trait SfnApi {
    fn describe_state_machine(&self, name: &str) -> SfnResult<Option<SfnStateMachine>>;
    fn create_state_machine(&self, sm: &SfnStateMachine) -> SfnResult<SfnStateMachine>;
    fn update_state_machine(&self, sm: &SfnStateMachine) -> SfnResult<SfnStateMachine>;
    fn publish_version(&self, arn: &str, hash: &str) -> SfnResult<(SfnVersion, bool)>;
    fn get_alias(&self, arn: &str, alias: &str) -> SfnResult<Option<SfnAlias>>;
    fn upsert_alias(&self, arn: &str, alias: &str, ver: &SfnVersion) -> SfnResult<SfnAlias>;
}

#[derive(Debug, Default)]
struct FakeSfnStore {
    machines: BTreeMap<String, SfnStateMachine>,
    versions: BTreeMap<String, Vec<SfnVersion>>,
    aliases: BTreeMap<(String, String), SfnAlias>,
}

/// Deterministic in-memory `SfnApi` fake with fault injection and write tracking.
#[derive(Debug, Default)]
pub struct FakeSfnApi {
    pub fail_on_publish: Cell<bool>,
    pub writes: Cell<usize>,
    store: RefCell<FakeSfnStore>,
}

impl SfnApi for FakeSfnApi {
    fn describe_state_machine(&self, name: &str) -> SfnResult<Option<SfnStateMachine>> {
        Ok(self.store.borrow().machines.get(name).cloned())
    }
    fn create_state_machine(&self, spec: &SfnStateMachine) -> SfnResult<SfnStateMachine> {
        let mut sm = spec.clone();
        sm.arn = format!("arn:aws:states:us-east-1:0:stateMachine:{}", sm.name);
        self.store
            .borrow_mut()
            .machines
            .insert(sm.name.clone(), sm.clone());
        self.writes.set(self.writes.get() + 1);
        Ok(sm)
    }
    fn update_state_machine(&self, spec: &SfnStateMachine) -> SfnResult<SfnStateMachine> {
        let mut st = self.store.borrow_mut();
        let Some(sm) = st.machines.values_mut().find(|m| m.arn == spec.arn) else {
            return Err(SfnError::NotFound(spec.arn.clone()));
        };
        if sm.machine_type != spec.machine_type {
            return Err(SfnError::ImmutableTypeChange {
                existing: sm.machine_type.clone(),
                desired: spec.machine_type.clone(),
            });
        }
        *sm = spec.clone();
        self.writes.set(self.writes.get() + 1);
        Ok(sm.clone())
    }
    fn publish_version(&self, arn: &str, hash: &str) -> SfnResult<(SfnVersion, bool)> {
        if self.fail_on_publish.get() {
            return Err(SfnError::ApiError("injected publish failure".into()));
        }
        let mut st = self.store.borrow_mut();
        let list = st.versions.entry(arn.into()).or_default();
        if let Some(prev) = list.last().filter(|v| v.definition_hash == hash) {
            return Ok((prev.clone(), false));
        }
        let version =
            u32::try_from(list.len() + 1).map_err(|e| SfnError::ApiError(e.to_string()))?;
        let ver = SfnVersion {
            state_machine_arn: arn.into(),
            version,
            version_arn: format!("{arn}:{version}"),
            definition_hash: hash.into(),
        };
        list.push(ver.clone());
        self.writes.set(self.writes.get() + 1);
        Ok((ver, true))
    }
    fn get_alias(&self, arn: &str, alias: &str) -> SfnResult<Option<SfnAlias>> {
        Ok(self
            .store
            .borrow()
            .aliases
            .get(&(arn.into(), alias.into()))
            .cloned())
    }
    fn upsert_alias(&self, arn: &str, alias: &str, ver: &SfnVersion) -> SfnResult<SfnAlias> {
        let out = SfnAlias {
            name: alias.into(),
            alias_arn: format!("{arn}:{alias}"),
            version: ver.version,
            version_arn: ver.version_arn.clone(),
            definition_hash: ver.definition_hash.clone(),
        };
        self.store
            .borrow_mut()
            .aliases
            .insert((arn.into(), alias.into()), out.clone());
        self.writes.set(self.writes.get() + 1);
        Ok(out)
    }
}

fn build_desired(name: &str, role: &str, wf: &WorkflowModel) -> SfnResult<SfnStateMachine> {
    let mtype = machine_type_for(&wf.wf_class)?;
    let def = serde_json::to_string(&render_asl(wf)?)
        .map_err(|e| SfnError::Serialization(e.to_string()))?;
    let hash = compute_hash(mtype, role, &def);
    Ok(SfnStateMachine {
        name: name.into(),
        arn: String::new(),
        role_arn: role.into(),
        machine_type: mtype.into(),
        definition: def,
        definition_hash: hash,
    })
}

/// Apply a Step Functions workflow with publish -> check -> pointer-last alias promotion.
pub fn apply_sfn_pointer_last(
    api: &dyn SfnApi,
    name: &str,
    role_arn: &str,
    alias_name: &str,
    workflow: &WorkflowModel,
    check: impl Fn(&SfnVersion) -> SfnResult<()>,
) -> SfnResult<SfnApplyResult> {
    if [name, role_arn, alias_name]
        .iter()
        .any(|s| s.trim().is_empty())
    {
        return Err(SfnError::InvalidWorkflow("empty name/role/alias".into()));
    }
    let mut desired = build_desired(name, role_arn, workflow)?;
    let existing = api.describe_state_machine(name)?;
    if let Some(sm) = &existing {
        if sm.machine_type != desired.machine_type {
            return Err(SfnError::ImmutableTypeChange {
                existing: sm.machine_type.clone(),
                desired: desired.machine_type.clone(),
            });
        }
        let observed_hash = compute_hash(&sm.machine_type, &sm.role_arn, &sm.definition);
        let alias_ok = api
            .get_alias(&sm.arn, alias_name)?
            .filter(|a| a.definition_hash == desired.definition_hash);
        if observed_hash == desired.definition_hash {
            if let Some(al) = alias_ok {
                return Ok(SfnApplyResult {
                    action: PlanAction::NoOp,
                    state_machine_arn: sm.arn.clone(),
                    version: al.version,
                    alias_arn: al.alias_arn,
                    definition_hash: al.definition_hash,
                    writes: 0,
                });
            }
        }
        desired.arn = sm.arn.clone();
    }
    let (sm, action) = match existing {
        Some(_) => (api.update_state_machine(&desired)?, PlanAction::Update),
        None => (api.create_state_machine(&desired)?, PlanAction::Create),
    };
    let (ver, published) = api.publish_version(&sm.arn, &desired.definition_hash)?;
    check(&ver)?;
    let al = api.upsert_alias(&sm.arn, alias_name, &ver)?;
    let writes = 2 + usize::from(published);
    Ok(SfnApplyResult {
        action,
        state_machine_arn: sm.arn,
        version: al.version,
        alias_arn: al.alias_arn,
        definition_hash: al.definition_hash,
        writes,
    })
}

#[cfg(test)]
#[path = "aws_sfn_tests.rs"]
mod tests;
