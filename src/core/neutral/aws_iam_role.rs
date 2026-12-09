//! FJ-SERVERLESS-001 W05: AWS `iam_role` lowering and fake-backed [`Provider`].

use super::{
    canonical_hash, validate_resource, ApplyOutcome, Capability, DestroyOutcome,
    NeutralResource as Res, NeutralSpec, ObservedState, Provider, ProviderError as E,
    RenderedResource,
};
use crate::core::types::neutral_types::{IdentityGrant, ServiceIdentitySpec};
use crate::core::types::PlanAction as A;
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

const VER: &str = "2012-10-17";
const POLICY_NAME: &str = "forjar-grants";

/// `(verb, service:arn_prefix, comma_separated_actions)` (spec §3.3 N03, §3.4 A01).
const VERBS: &[(&str, &str, &str)] = &[
    ("start", "states:stateMachine:", "states:StartExecution"),
    ("invoke", "lambda:function:", "lambda:InvokeFunction"),
    (
        "write",
        "logs:log-group:",
        "logs:CreateLogStream,logs:PutLogEvents",
    ),
    ("send", "sqs:", "sqs:SendMessage"),
    ("receive", "sqs:", "sqs:ReceiveMessage"),
    ("delete", "sqs:", "sqs:DeleteMessage"),
    ("change_visibility", "sqs:", "sqs:ChangeMessageVisibility"),
    (
        "pull",
        "ecr:repository/",
        "ecr:BatchCheckLayerAvailability,ecr:BatchGetImage,ecr:GetDownloadUrlForLayer",
    ),
    (
        "push",
        "ecr:repository/",
        "ecr:CompleteLayerUpload,ecr:InitiateLayerUpload,ecr:PutImage,ecr:UploadLayerPart",
    ),
];

/// Canonical AWS `iam_role` state rendered from `ServiceIdentitySpec`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IamRoleState {
    pub role_name: String,
    pub trust_policy: serde_json::Value,
    pub inline_policy_name: String,
    pub inline_policy: serde_json::Value,
}

type GrantsMap = BTreeMap<String, BTreeSet<String>>;

fn bad(m: impl Into<String>) -> E {
    E::InvalidResource(m.into())
}
fn jerr(e: serde_json::Error) -> E {
    E::Backend(e.to_string())
}
fn non_empty(id: &str) -> Result<(), E> {
    (!id.trim().is_empty())
        .then_some(())
        .ok_or_else(|| bad("empty id"))
}

fn validate_role_name(n: &str) -> Result<&str, E> {
    let ok = n
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"+=,.@_-".contains(&b));
    if n.is_empty() || n.len() > 64 || !ok {
        return Err(bad(format!("invalid IAM role name '{n}'")));
    }
    Ok(n)
}

fn trust_principal(kind: Option<&str>) -> Result<&'static str, E> {
    match kind {
        Some("function") => Ok("lambda.amazonaws.com"),
        Some("workflow") => Ok("states.amazonaws.com"),
        Some("compute") => Ok("ec2.amazonaws.com"),
        Some("consumer" | "merge") => Ok("rolesanywhere.amazonaws.com"),
        Some(o) => Err(bad(format!("unsupported identity_for '{o}'"))),
        None => Err(bad("missing identity_for")),
    }
}

fn trust_doc(svc: &str) -> serde_json::Value {
    serde_json::json!({"Version": VER, "Statement": [{"Effect": "Allow", "Principal": {"Service": svc}, "Action": "sts:AssumeRole"}]})
}

fn add_tracing(verbs: &[String], out: &mut GrantsMap) -> Result<(), E> {
    if verbs.iter().any(|v| v != "write") {
        return Err(bad("tracing grant only supports 'write'"));
    }
    let e = out.entry("*".into()).or_default();
    e.extend(["xray:PutTelemetryRecords", "xray:PutTraceSegments"].map(String::from));
    Ok(())
}

fn add_secret(
    sec: &str,
    verbs: &[String],
    ctx: (&str, &str),
    out: &mut GrantsMap,
) -> Result<(), E> {
    let p = sec.trim_start_matches('/');
    if p.is_empty() || p.contains(['*', '?']) || verbs.iter().any(|v| v != "read") {
        return Err(bad(format!("invalid secret grant '{sec}'")));
    }
    let arn = format!("arn:aws:ssm:{}:{}:parameter/{p}", ctx.0, ctx.1);
    out.entry(arn)
        .or_default()
        .insert("ssm:GetParameter".into());
    Ok(())
}

fn add_resource(g: &IdentityGrant, ctx: (&str, &str), out: &mut GrantsMap) -> Result<(), E> {
    if g.to.trim().is_empty() || g.to.contains(['*', '?']) {
        return Err(bad(format!("invalid grant target '{}'", g.to)));
    }
    for v in &g.verbs {
        let Some(&(_, sp, acts)) = VERBS.iter().find(|r| r.0 == v) else {
            return Err(bad(format!("unsupported verb '{v}'")));
        };
        let (svc, pfx) = sp.split_once(':').unwrap_or((sp, ""));
        let arn = format!("arn:aws:{svc}:{}:{}:{pfx}{}", ctx.0, ctx.1, g.to);
        out.entry(arn)
            .or_default()
            .extend(acts.split(',').map(String::from));
    }
    Ok(())
}

fn apply_grant(g: &IdentityGrant, ctx: (&str, &str), out: &mut GrantsMap) -> Result<(), E> {
    if g.verbs.is_empty() {
        return Err(bad(format!("empty verbs for '{}'", g.to)));
    }
    if g.to == "tracing" {
        return add_tracing(&g.verbs, out);
    }
    if let Some(sec) = g.to.strip_prefix("secret:") {
        return add_secret(sec, &g.verbs, ctx, out);
    }
    add_resource(g, ctx, out)
}

/// Lower a neutral [`ServiceIdentitySpec`] into a canonical [`IamRoleState`].
pub fn lower_service_identity(
    id: &str,
    spec: &ServiceIdentitySpec,
    region: &str,
    account_id: &str,
) -> Result<IamRoleState, E> {
    let role_name = validate_role_name(spec.identity_name.as_deref().unwrap_or(id))?.to_string();
    let principal = trust_principal(spec.identity_for.as_deref())?;
    let mut by_res = GrantsMap::new();
    for g in &spec.identity_grants {
        apply_grant(g, (region, account_id), &mut by_res)?;
    }
    let stmts: Vec<_> = by_res.into_iter().map(|(r, a)| {
        serde_json::json!({"Effect": "Allow", "Action": a.into_iter().collect::<Vec<_>>(), "Resource": r})
    }).collect();
    Ok(IamRoleState {
        role_name,
        trust_policy: trust_doc(principal),
        inline_policy_name: POLICY_NAME.into(),
        inline_policy: serde_json::json!({"Version": VER, "Statement": stmts}),
    })
}

/// AWS IAM role API trait (SDK adapter or in-memory fake).
pub trait IamRoleApi {
    fn get_role(&self, id: &str) -> Result<Option<IamRoleState>, E>;
    fn put_role(&self, id: &str, role: &IamRoleState) -> Result<usize, E>;
    fn delete_role(&self, id: &str) -> Result<bool, E>;
}

/// Deterministic in-memory fake AWS IAM client with drift and read-fault injection.
#[derive(Debug, Default)]
pub struct FakeIamApi {
    pub fail_reads: Cell<bool>,
    roles: RefCell<BTreeMap<String, IamRoleState>>,
}

impl FakeIamApi {
    pub fn inject_drift(&self, id: &str, drifted: IamRoleState) -> Result<(), E> {
        let mut roles = self.roles.borrow_mut();
        if !roles.contains_key(id) {
            return Err(E::NotFound(id.into()));
        }
        roles.insert(id.into(), drifted);
        Ok(())
    }
}

impl IamRoleApi for FakeIamApi {
    fn get_role(&self, id: &str) -> Result<Option<IamRoleState>, E> {
        if self.fail_reads.get() {
            return Err(E::Backend("iam read failure".into()));
        }
        Ok(self.roles.borrow().get(id).cloned())
    }

    fn put_role(&self, id: &str, role: &IamRoleState) -> Result<usize, E> {
        let mut roles = self.roles.borrow_mut();
        let writes = if roles.contains_key(id) { 1 } else { 2 };
        roles.insert(id.into(), role.clone());
        Ok(writes)
    }

    fn delete_role(&self, id: &str) -> Result<bool, E> {
        self.roles
            .borrow_mut()
            .remove(id)
            .map(|_| true)
            .ok_or_else(|| E::NotFound(id.into()))
    }
}

fn to_rendered(id: &str, st: &IamRoleState) -> Result<Vec<RenderedResource>, E> {
    Ok(vec![RenderedResource {
        kind: "iam_role".into(),
        id: id.into(),
        body: serde_json::to_value(st).map_err(jerr)?,
    }])
}

/// AWS `iam_role` provider slice for `Capability::ServiceIdentity`.
#[derive(Debug)]
pub struct AwsIamRoleProvider<A: IamRoleApi = FakeIamApi> {
    pub api: A,
    pub region: String,
    pub account_id: String,
}

impl AwsIamRoleProvider<FakeIamApi> {
    pub fn fake() -> Self {
        Self {
            api: FakeIamApi::default(),
            region: "us-east-1".into(),
            account_id: "000000000000".into(),
        }
    }
}

impl<C: IamRoleApi> Provider for AwsIamRoleProvider<C> {
    fn name(&self) -> &str {
        "aws"
    }
    fn supports(&self, cap: Capability) -> bool {
        cap == Capability::ServiceIdentity
    }

    fn render(&self, r: &Res) -> Result<Vec<RenderedResource>, E> {
        validate_resource(self, r)?;
        let NeutralSpec::ServiceIdentity(spec) = &r.spec else {
            return Err(E::UnsupportedCapability(
                "aws".into(),
                r.spec.required_capabilities()[0],
            ));
        };
        let st = lower_service_identity(&r.id, spec, &self.region, &self.account_id)?;
        to_rendered(&r.id, &st)
    }

    fn observe(&self, id: &str) -> Result<Option<ObservedState>, E> {
        non_empty(id)?;
        let Some(st) = self.api.get_role(id)? else {
            return Ok(None);
        };
        let r = to_rendered(id, &st)?;
        let (state_hash, attributes) =
            (canonical_hash(&r)?, serde_json::to_value(&r).map_err(jerr)?);
        Ok(Some(ObservedState {
            state_hash,
            attributes,
        }))
    }

    fn apply(&self, r: &Res) -> Result<ApplyOutcome, E> {
        let p = self.plan(r)?;
        let writes = if p.action == A::NoOp {
            0
        } else {
            let st: IamRoleState =
                serde_json::from_value(p.rendered[0].body.clone()).map_err(jerr)?;
            self.api.put_role(&r.id, &st)?
        };
        Ok(ApplyOutcome {
            action: p.action,
            state_hash: p.desired_hash,
            writes,
        })
    }

    fn destroy(&self, id: &str) -> Result<DestroyOutcome, E> {
        non_empty(id)?;
        Ok(DestroyOutcome(self.api.delete_role(id)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::neutral::contract::assert_rejects_unsupported_capability;

    fn mk(id: &str, yaml: &str) -> Res {
        Res {
            id: id.into(),
            spec: serde_yaml_ng::from_str(yaml).expect(id),
        }
    }

    fn dec(r: &[RenderedResource]) -> IamRoleState {
        serde_json::from_value(r[0].body.clone()).expect("decode")
    }
    fn svc(st: &IamRoleState) -> Option<&str> {
        st.trust_policy["Statement"][0]["Principal"]["Service"].as_str()
    }

    #[test]
    fn iam_role_lifecycle_noop_update_drift_repair_and_destroy() {
        let p = AwsIamRoleProvider::fake();
        let obs = |id| p.observe(id).expect("o").map(|s| s.state_hash);
        assert_eq!(p.name(), "aws");
        let v1 = mk("rx", "type: service_identity\nidentity_name: gh-rx\nidentity_for: function\nidentity_grants: [{to: router, verbs: [start]}, {to: logs, verbs: [write]}, {to: 'secret:fleet/k', verbs: [read]}, {to: tracing, verbs: [write]}]");
        let (p1, a1) = (p.plan(&v1).expect("p1"), p.apply(&v1).expect("a1"));
        assert!(p1.action == A::Create && p1.observed_hash.is_none());
        assert!(a1.action == A::Create && a1.writes > 0 && a1.state_hash == p1.desired_hash);
        assert_eq!(obs("rx").as_deref(), Some(a1.state_hash.as_str()));
        assert_eq!(p.plan(&v1).expect("np").action, A::NoOp);
        assert_eq!(p.apply(&v1).expect("a2").writes, 0);

        let v2 = mk("rx", "type: service_identity\nidentity_name: gh-rx\nidentity_for: workflow\nidentity_grants: [{to: agents, verbs: [send]}]");
        let (p2, a3) = (p.plan(&v2).expect("p2"), p.apply(&v2).expect("a3"));
        assert!(p2.action == A::Update && p2.desired_hash != a1.state_hash);
        assert!(a3.action == A::Update && a3.writes > 0);
        assert_eq!(p.plan(&v2).expect("np").action, A::NoOp);

        let mut d = dec(&p2.rendered);
        d.trust_policy = trust_doc("ec2.amazonaws.com");
        p.api.inject_drift("rx", d).expect("drift");
        assert_eq!(p.plan(&v2).expect("dp").action, A::Update);
        let fx = p.apply(&v2).expect("fx");
        assert!(fx.writes > 0 && fx.state_hash == a3.state_hash);
        assert_eq!(obs("rx").as_deref(), Some(a3.state_hash.as_str()));
        assert_eq!(p.plan(&v2).expect("fp").action, A::NoOp);
        assert!(p.destroy("rx").expect("rm").0 && obs("rx").is_none());
        assert!(matches!(p.destroy("rx"), Err(E::NotFound(_))));
    }

    #[test]
    fn deterministic_rendering_and_principals() {
        let p = AwsIamRoleProvider::fake();
        let a = mk("p", "type: service_identity\nidentity_name: puller\nidentity_for: consumer\nidentity_grants: [{to: q, verbs: [change_visibility, delete, receive]}, {to: tracing, verbs: [write]}]");
        let b = mk("p", "type: service_identity\nidentity_name: puller\nidentity_for: consumer\nidentity_grants: [{to: tracing, verbs: [write]}, {to: q, verbs: [receive, delete, change_visibility]}]");
        let (ra, rb) = (p.render(&a).expect("a"), p.render(&b).expect("b"));
        assert_eq!(ra, rb);
        assert_eq!(canonical_hash(&ra), canonical_hash(&rb));
        let st = dec(&ra);
        assert_eq!(svc(&st), Some("rolesanywhere.amazonaws.com"));
        for s in st.inline_policy["Statement"].as_array().expect("arr") {
            let acts = s["Action"].as_array().expect("acts");
            assert!(acts.iter().all(|v| !v.as_str().expect("s").contains('*')));
            if s["Resource"] == "*" {
                assert_eq!(acts, &["xray:PutTelemetryRecords", "xray:PutTraceSegments"]);
            }
        }
        let c = mk("s", "type: service_identity\nidentity_name: seat\nidentity_for: compute\nidentity_grants: [{to: imgs, verbs: [pull]}]");
        assert_eq!(
            svc(&dec(&p.render(&c).expect("ec2"))),
            Some("ec2.amazonaws.com")
        );
    }

    #[test]
    fn inline_policy_exact_json_grant_lowering() {
        let p = AwsIamRoleProvider::fake();
        let res = mk(
            "mix",
            "type: service_identity\nidentity_name: mix-role\nidentity_for: function\nidentity_grants:\n\
             - {to: router, verbs: [start]}\n\
             - {to: imgs, verbs: [pull]}\n\
             - {to: q, verbs: [send, receive]}\n\
             - {to: q, verbs: [receive, delete]}\n\
             - {to: 'secret:/fleet/k', verbs: [read]}\n\
             - {to: tracing, verbs: [write]}",
        );
        let st = dec(&p.render(&res).expect("render"));
        assert_eq!(
            st.inline_policy,
            serde_json::json!({
                "Version": "2012-10-17",
                "Statement": [
                    {"Effect": "Allow", "Action": ["xray:PutTelemetryRecords", "xray:PutTraceSegments"], "Resource": "*"},
                    {"Effect": "Allow", "Action": ["ecr:BatchCheckLayerAvailability", "ecr:BatchGetImage", "ecr:GetDownloadUrlForLayer"], "Resource": "arn:aws:ecr:us-east-1:000000000000:repository/imgs"},
                    {"Effect": "Allow", "Action": ["sqs:DeleteMessage", "sqs:ReceiveMessage", "sqs:SendMessage"], "Resource": "arn:aws:sqs:us-east-1:000000000000:q"},
                    {"Effect": "Allow", "Action": ["ssm:GetParameter"], "Resource": "arn:aws:ssm:us-east-1:000000000000:parameter/fleet/k"},
                    {"Effect": "Allow", "Action": ["states:StartExecution"], "Resource": "arn:aws:states:us-east-1:000000000000:stateMachine:router"}
                ]
            })
        );
    }

    #[test]
    fn iam_role_state_round_trips_and_rejects_unknown_fields() {
        let p = AwsIamRoleProvider::fake();
        let res = mk(
            "rt",
            "type: service_identity\nidentity_name: rt-role\nidentity_for: function\nidentity_grants: [{to: q, verbs: [send]}]",
        );
        let st = dec(&p.render(&res).expect("render"));
        let mut v = serde_json::to_value(&st).expect("to_value");
        assert_eq!(
            serde_json::from_value::<IamRoleState>(v.clone()).expect("rt"),
            st
        );
        v["extra_key"] = serde_json::json!(1);
        let err = serde_json::from_value::<IamRoleState>(v).expect_err("unknown field");
        assert!(err.to_string().contains("extra_key"), "{err}");
    }

    #[test]
    fn validation_refusals_capability_and_read_errors() {
        let p = AwsIamRoleProvider::fake();
        for y in [
            "type: service_identity\nidentity_for: bogus",
            "type: service_identity\nidentity_name: ok",
            "type: service_identity\nidentity_name: ''\nidentity_for: function",
            "type: service_identity\nidentity_name: 'bad role*'\nidentity_for: function",
            "type: service_identity\nidentity_for: function\nidentity_grants: [{to: '*', verbs: [send]}]",
            "type: service_identity\nidentity_for: function\nidentity_grants: [{to: 'q?', verbs: [send]}]",
            "type: service_identity\nidentity_for: function\nidentity_grants: [{to: q, verbs: [admin]}]",
            "type: service_identity\nidentity_for: function\nidentity_grants: [{to: q, verbs: []}]",
            "type: service_identity\nidentity_for: function\nidentity_grants: [{to: tracing, verbs: [read]}]",
            "type: service_identity\nidentity_for: function\nidentity_grants: [{to: 'secret:a/*', verbs: [read]}]",
            "type: service_identity\nidentity_for: function\nidentity_grants: [{to: 'secret:a/?', verbs: [read]}]",
        ] {
            assert!(matches!(p.render(&mk("r", y)), Err(E::InvalidResource(_))), "{y}");
        }
        assert_rejects_unsupported_capability(&p, &mk("q", "type: queue"), Capability::Queue)
            .expect("cap");
        p.api.fail_reads.set(true);
        assert!(matches!(p.observe("r"), Err(E::Backend(_))));
        assert!(matches!(p.observe(""), Err(E::InvalidResource(_))));
        assert!(matches!(p.destroy(""), Err(E::InvalidResource(_))));
    }
}
