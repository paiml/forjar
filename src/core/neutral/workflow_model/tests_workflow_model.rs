use super::{validate_workflow_model as val, WorkflowModelError as E, *};
use crate::core::error::ForjarError;
use crate::core::types::neutral_types::WorkflowSpec;
use std::collections::BTreeMap;

fn st(kind: &str) -> ModelStep {
    ModelStep {
        kind: kind.into(),
        ..ModelStep::default()
    }
}

fn wf(class: &str, start: &str, items: Vec<(&str, ModelStep)>) -> WorkflowModel {
    WorkflowModel {
        name: "wf".into(),
        wf_class: class.into(),
        start: start.into(),
        wf_timeout_s: 60,
        steps: items.into_iter().map(|(k, v)| (k.into(), v)).collect(),
    }
}

fn linear() -> WorkflowModel {
    let mut s1 = st("task");
    s1.next = Some("done".into());
    s1.retry_max = Some(3);
    s1.timeout_s = Some(10);
    let items = vec![("ingest", s1), ("done", st("pass"))];
    wf("short", "ingest", items)
}

fn check_err(m: &WorkflowModel, want: E, needle: &str) {
    let err = val(m).unwrap_err();
    assert_eq!(err, want);
    assert!(err.to_string().contains(needle));
}

#[test]
fn valid_linear_choice_parallel_and_durable_callback() {
    assert!(val(&linear()).is_ok());

    let mut route = st("choice");
    route.branches = vec!["fast".into(), "slow".into()];
    let mut slow = st("wait");
    slow.next = Some("fast".into());
    let cs = vec![("route", route), ("fast", st("pass")), ("slow", slow)];
    assert!(val(&wf("short", "route", cs)).is_ok());

    let mut fan = st("parallel");
    fan.branches = vec!["a".into(), "b".into()];
    fan.catch = Some("fb".into());
    let ps = vec![
        ("fan", fan),
        ("a", st("task")),
        ("b", st("callback")),
        ("fb", st("pass")),
    ];
    assert!(val(&wf("durable", "fan", ps)).is_ok());
}

#[test]
fn rejects_unsupported_step_kind_and_converts_error() {
    let mut m = linear();
    m.steps.insert("ingest".into(), st("magic"));
    let want = E::UnsupportedStepKind {
        step: "ingest".into(),
        kind: "magic".into(),
    };
    check_err(&m, want.clone(), "magic");
    let fe: ForjarError = want.into();
    assert!(fe.to_string().contains("ingest"));
}

#[test]
fn rejects_graph_invariants() {
    let mut m = linear();
    m.start = "ghost".into();
    check_err(&m, E::MissingStartStep("ghost".into()), "ghost");

    let mut m2 = linear();
    m2.steps.get_mut("ingest").unwrap().next = Some("x".into());
    check_err(&m2, E::UnknownTarget("ingest".into(), "x".into()), "x");

    let mut m3 = linear();
    m3.steps.insert("orphan".into(), st("pass"));
    check_err(&m3, E::UnreachableStep("orphan".into()), "orphan");

    let mut cyc = linear();
    cyc.steps.get_mut("done").unwrap().next = Some("ingest".into());
    check_err(&cyc, E::CycleDetected("ingest".into()), "cycle");
}

#[test]
fn rejects_bounds_and_non_durable_callback() {
    let mut r = linear();
    r.steps.get_mut("ingest").unwrap().retry_max = Some(11);
    check_err(&r, E::RetryBoundExceeded("ingest".into(), 11), "11");

    let mut st0 = linear();
    st0.steps.get_mut("ingest").unwrap().timeout_s = Some(0);
    check_err(&st0, E::InvalidTimeout("ingest".into(), 0), "0s");

    let mut wt0 = linear();
    wt0.wf_timeout_s = 0;
    check_err(&wt0, E::InvalidTimeout("workflow".into(), 0), "workflow");

    let mut cb = linear();
    cb.steps.insert("done".into(), st("callback"));
    let want = E::CallbackRequiresDurable("done".into(), "short".into());
    check_err(&cb, want, "durable");

    let mut ep = linear();
    ep.steps.insert("done".into(), st("parallel"));
    check_err(
        &ep,
        E::EmptyBranches("done".into(), "parallel".into()),
        "branch",
    );

    let mut ec = linear();
    ec.steps.insert("done".into(), st("choice"));
    check_err(
        &ec,
        E::EmptyBranches("done".into(), "choice".into()),
        "branch",
    );
}

#[test]
fn serde_roundtrip_unknown_fields_and_spec_integration() {
    let orig = linear();
    let yaml = serde_yaml_ng::to_string(&orig).unwrap();
    let back: WorkflowModel = serde_yaml_ng::from_str(&yaml).unwrap();
    assert_eq!(orig, back);
    let json = serde_json::to_string(&orig).unwrap();
    assert_eq!(orig, serde_json::from_str::<WorkflowModel>(&json).unwrap());
    assert!(serde_yaml_ng::from_str::<WorkflowModel>(&format!("{yaml}\nextra: 1\n")).is_err());

    let mk = |body: &str| WorkflowSpec {
        wf_name: Some("s".into()),
        wf_class: Some("durable".into()),
        wf_start_at: Some("s1".into()),
        wf_steps: BTreeMap::from([("s1".into(), serde_yaml_ng::from_str(body).unwrap())]),
        ..WorkflowSpec::default()
    };
    let ok_m = WorkflowModel::from_spec(&mk("kind: task\ntimeout_s: 5\n"), 30).unwrap();
    assert!(val(&ok_m).is_ok());
    let e = WorkflowModel::from_spec(&mk("kind: task\nbogus: 1\n"), 30).unwrap_err();
    assert!(matches!(e, E::InvalidStepSpec(ref s, _) if s == "s1"));
    assert!(e.to_string().contains("s1"));
}
