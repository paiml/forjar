//! FJ-SERVERLESS-001 W14: ASL renderer, `SfnApi`, pointer-last apply, and fake adapter.

use super::workflow_model::{
    validate_workflow_model, ModelStep, ModelStepKind as K, WorkflowModel, WorkflowModelError,
};
use crate::core::types::PlanAction;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;

/// Typed error taxonomy for Step Functions rendering and apply operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SfnError {
    InvalidWorkflow(String),
    NotFound(String),
    ApiError(String),
    CheckFailed(String),
    Serialization(String),
}
impl fmt::Display for SfnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWorkflow(m) => write!(f, "invalid workflow: {m}"),
            Self::NotFound(id) => write!(f, "sfn resource '{id}' not found"),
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
pub struct SfnVersion {
    pub state_machine_arn: String,
    pub version: u32,
    pub version_arn: String,
    pub definition_hash: String,
}
/// Mutable Step Functions alias pointing to a published version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SfnAlias {
    pub name: String,
    pub alias_arn: String,
    pub version: u32,
    pub version_arn: String,
    pub definition_hash: String,
}
/// Outcome of a pointer-last Step Functions apply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// Render a validated [`WorkflowModel`] into canonical AWS Step Functions ASL JSON.
pub fn render_asl(workflow: &WorkflowModel) -> SfnResult<Value> {
    validate_workflow_model(workflow)?;
    let mut states = Obj::new();
    for (name, step) in &workflow.steps {
        states.insert(name.clone(), render_step(name, step)?);
    }
    let comment = format!("forjar: {}", workflow.name);
    to_val(&obj(&[
        ("Comment", json!(comment)),
        ("StartAt", json!(workflow.start)),
        ("States", to_val(&states)?),
        ("TimeoutSeconds", json!(workflow.wf_timeout_s)),
    ]))
}

fn render_step(name: &str, step: &ModelStep) -> SfnResult<Value> {
    let kind = K::parse(&step.kind)
        .ok_or_else(|| SfnError::InvalidWorkflow(format!("unsupported kind '{}'", step.kind)))?;
    let mut s = match kind {
        K::Task | K::Callback => task_obj(name, step, kind == K::Callback),
        K::Wait => obj(&[
            ("Type", json!("Wait")),
            ("Seconds", json!(step.timeout_s.unwrap_or(1))),
        ]),
        K::Choice => {
            let f = |b: &String| json!({"Next": b, "StringEquals": b, "Variable": "$.branch"});
            let ch: Vec<Value> = step.branches.iter().map(f).collect();
            let mut c = obj(&[("Type", json!("Choice")), ("Choices", Value::Array(ch))]);
            if let Some(d) = &step.next {
                c.insert("Default".into(), json!(d));
            }
            return to_val(&c);
        }
        K::Parallel => {
            let f =
                |b: &String| json!({"StartAt": b, "States": {b: {"End": true, "Type": "Pass"}}});
            let br: Vec<Value> = step.branches.iter().map(f).collect();
            let mut p = obj(&[("Type", json!("Parallel")), ("Branches", Value::Array(br))]);
            attach_policy(step, &mut p);
            p
        }
        K::Pass => obj(&[("Type", json!("Pass"))]),
    };
    let (k, v) = step
        .next
        .as_deref()
        .map_or(("End", json!(true)), |n| ("Next", json!(n)));
    s.insert(k.into(), v);
    to_val(&s)
}

fn task_obj(name: &str, step: &ModelStep, cb: bool) -> Obj {
    let suf = if cb { ".waitForTaskToken" } else { "" };
    let res = format!("arn:aws:states:::forjar:{name}{suf}");
    let mut s = obj(&[("Type", json!("Task")), ("Resource", json!(res))]);
    if let Some(t) = step.timeout_s {
        s.insert("TimeoutSeconds".into(), json!(t));
    }
    attach_policy(step, &mut s);
    s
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

/// AWS Step Functions API seam (fake-backed in tests, SDK adapter in live mode).
pub trait SfnApi {
    fn describe_state_machine(&self, name: &str) -> SfnResult<Option<SfnStateMachine>>;
    fn create_state_machine(&self, sm: &SfnStateMachine) -> SfnResult<SfnStateMachine>;
    fn update_state_machine(&self, sm: &SfnStateMachine) -> SfnResult<SfnStateMachine>;
    fn publish_version(&self, arn: &str, hash: &str) -> SfnResult<SfnVersion>;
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
        *sm = spec.clone();
        self.writes.set(self.writes.get() + 1);
        Ok(sm.clone())
    }
    fn publish_version(&self, arn: &str, hash: &str) -> SfnResult<SfnVersion> {
        if self.fail_on_publish.get() {
            return Err(SfnError::ApiError("injected publish failure".into()));
        }
        let mut st = self.store.borrow_mut();
        let list = st.versions.entry(arn.into()).or_default();
        if let Some(prev) = list.last().filter(|v| v.definition_hash == hash) {
            return Ok(prev.clone());
        }
        let version = (list.len() as u32) + 1;
        let ver = SfnVersion {
            state_machine_arn: arn.into(),
            version,
            version_arn: format!("{arn}:{version}"),
            definition_hash: hash.into(),
        };
        list.push(ver.clone());
        self.writes.set(self.writes.get() + 1);
        Ok(ver)
    }
    fn get_alias(&self, arn: &str, alias: &str) -> SfnResult<Option<SfnAlias>> {
        let st = self.store.borrow();
        Ok(st.aliases.get(&(arn.into(), alias.into())).cloned())
    }
    fn upsert_alias(&self, arn: &str, alias: &str, ver: &SfnVersion) -> SfnResult<SfnAlias> {
        let out = SfnAlias {
            name: alias.into(),
            alias_arn: format!("{arn}:{alias}"),
            version: ver.version,
            version_arn: ver.version_arn.clone(),
            definition_hash: ver.definition_hash.clone(),
        };
        let mut st = self.store.borrow_mut();
        st.aliases.insert((arn.into(), alias.into()), out.clone());
        self.writes.set(self.writes.get() + 1);
        Ok(out)
    }
}

fn mk_result(action: PlanAction, arn: String, al: SfnAlias, writes: usize) -> SfnApplyResult {
    SfnApplyResult {
        action,
        state_machine_arn: arn,
        version: al.version,
        alias_arn: al.alias_arn,
        definition_hash: al.definition_hash,
        writes,
    }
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
    let def = serde_json::to_string(&render_asl(workflow)?)
        .map_err(|e| SfnError::Serialization(e.to_string()))?;
    let hash = blake3::hash(def.as_bytes()).to_hex().to_string();
    let existing = api.describe_state_machine(name)?;
    if let Some(sm) = &existing {
        let hit = api
            .get_alias(&sm.arn, alias_name)?
            .filter(|a| a.definition_hash == hash);
        if let Some(al) = hit {
            return Ok(mk_result(PlanAction::NoOp, sm.arn.clone(), al, 0));
        }
    }
    let dur = workflow.wf_class == "durable";
    let arn = existing.as_ref().map(|p| p.arn.clone()).unwrap_or_default();
    let desired = SfnStateMachine {
        name: name.into(),
        arn,
        role_arn: role_arn.into(),
        machine_type: if dur { "STANDARD" } else { "EXPRESS" }.into(),
        definition: def,
        definition_hash: hash.clone(),
    };
    let (sm, action) = match existing {
        Some(_) => (api.update_state_machine(&desired)?, PlanAction::Update),
        None => (api.create_state_machine(&desired)?, PlanAction::Create),
    };
    let ver = api.publish_version(&sm.arn, &hash)?;
    check(&ver)?;
    let al = api.upsert_alias(&sm.arn, alias_name, &ver)?;
    Ok(mk_result(action, sm.arn, al, 3))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wf(t: u32) -> WorkflowModel {
        let raw = format!(
            r#"{{"name":"router","wf_class":"durable","start":"dispatch","wf_timeout_s":300,"steps":{{"dispatch":{{"kind":"task","next":"route","catch":"dlq","retry_max":3,"timeout_s":{t}}},"route":{{"kind":"choice","next":"done","branches":["fanout","delay"]}},"fanout":{{"kind":"parallel","next":"done","branches":["done"]}},"delay":{{"kind":"wait","next":"done","timeout_s":5}},"dlq":{{"kind":"pass"}},"done":{{"kind":"pass"}}}}}}"#
        );
        serde_json::from_str(&raw).unwrap()
    }
    #[test]
    fn golden_deterministic_asl_json() {
        let got = serde_json::to_string(&render_asl(&wf(30)).unwrap()).unwrap();
        let expected = r#"{"Comment":"forjar: router","StartAt":"dispatch","States":{"delay":{"Next":"done","Seconds":5,"Type":"Wait"},"dispatch":{"Catch":[{"ErrorEquals":["States.ALL"],"Next":"dlq"}],"Next":"route","Resource":"arn:aws:states:::forjar:dispatch","Retry":[{"BackoffRate":2.0,"ErrorEquals":["States.ALL"],"IntervalSeconds":2,"MaxAttempts":3}],"TimeoutSeconds":30,"Type":"Task"},"dlq":{"End":true,"Type":"Pass"},"done":{"End":true,"Type":"Pass"},"fanout":{"Branches":[{"StartAt":"done","States":{"done":{"End":true,"Type":"Pass"}}}],"Next":"done","Type":"Parallel"},"route":{"Choices":[{"Next":"fanout","StringEquals":"fanout","Variable":"$.branch"},{"Next":"delay","StringEquals":"delay","Variable":"$.branch"}],"Default":"done","Type":"Choice"}},"TimeoutSeconds":300}"#;
        assert_eq!(got, expected);
    }
    #[test]
    fn pointer_last_idempotency_check_and_fault_injection() {
        let (api, role) = (FakeSfnApi::default(), "arn:aws:iam::0:role/sfn");
        let go = |t, ok: bool| {
            let chk = |_: &SfnVersion| {
                ok.then_some(())
                    .ok_or_else(|| SfnError::CheckFailed("bad".into()))
            };
            apply_sfn_pointer_last(&api, "router", role, "live", &wf(t), chk)
        };
        let r1 = go(30, true).unwrap();
        assert!(r1.action == PlanAction::Create && r1.version == 1 && api.writes.get() == 3);
        let r2 = go(30, true).unwrap();
        assert!(r2.action == PlanAction::NoOp && r2.writes == 0 && api.writes.get() == 3);
        let arn = &r1.state_machine_arn;
        let v = || api.get_alias(arn, "live").unwrap().unwrap().version;
        assert!(matches!(go(45, false), Err(SfnError::CheckFailed(_))) && v() == 1);
        let r3 = go(45, true).unwrap();
        assert_eq!((r3.action, r3.version, v()), (PlanAction::Update, 2, 2));
        api.fail_on_publish.set(true);
        assert!(matches!(go(60, true), Err(SfnError::ApiError(_))) && v() == 2);
    }
}
