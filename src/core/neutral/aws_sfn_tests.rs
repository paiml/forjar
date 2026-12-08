use super::*;

fn wf(t: u32, cls: &str) -> WorkflowModel {
    let raw = format!(
        r#"{{"name":"router","wf_class":"{cls}","start":"dispatch","wf_timeout_s":300,"steps":{{"dispatch":{{"kind":"task","next":"route","catch":"dlq","retry_max":3,"timeout_s":{t}}},"route":{{"kind":"choice","next":"done","branches":["fanout","delay"]}},"fanout":{{"kind":"parallel","next":"done","branches":["notify"]}},"notify":{{"kind":"callback","next":"done"}},"delay":{{"kind":"wait","next":"done","timeout_s":5}},"dlq":{{"kind":"pass"}},"done":{{"kind":"pass"}}}}}}"#
    );
    serde_json::from_str(&raw).unwrap()
}

#[test]
fn golden_deterministic_asl_and_validation() {
    let asl = render_asl(&wf(30, "durable")).unwrap();
    let f = &asl["States"]["fanout"]["Branches"][0];
    let n = &f["States"]["fanout::notify"];
    assert_eq!(f["StartAt"], "fanout::notify");
    assert_eq!(
        n["Resource"],
        "arn:aws:states:::lambda:invoke.waitForTaskToken"
    );
    assert_eq!(n["Parameters"]["Payload"]["TaskToken.$"], "$$.Task.Token");
    assert_eq!(
        asl["States"]["dispatch"]["Resource"],
        "arn:aws:states:::lambda:invoke"
    );
    assert!(render_asl(&wf(30, "short")).is_err());
    let mut bw = wf(30, "durable");
    bw.steps.get_mut("delay").unwrap().timeout_s = None;
    assert!(render_asl(&bw).is_err());
    let mut bs = wf(30, "durable");
    bs.start = "missing".into();
    assert!(render_asl(&bs).is_err());
}

#[test]
fn pointer_last_role_drift_revert_and_errors() {
    let (api, r1_arn, r2_arn) = (
        FakeSfnApi::default(),
        "arn:aws:iam::0:role/s1",
        "arn:aws:iam::0:role/s2",
    );
    let go = |w: &WorkflowModel, r: &str, ok: bool| {
        apply_sfn_pointer_last(&api, "router", r, "live", w, |_| {
            ok.then_some(())
                .ok_or_else(|| SfnError::CheckFailed("bad".into()))
        })
    };
    assert!(
        apply_sfn_pointer_last(&api, "", r1_arn, "live", &wf(30, "durable"), |_| Ok(())).is_err()
    );
    let a = go(&wf(30, "durable"), r1_arn, true).unwrap();
    assert_eq!((a.action, a.version, a.writes), (PlanAction::Create, 1, 3));
    assert_eq!(
        go(&wf(30, "durable"), r1_arn, true).unwrap().action,
        PlanAction::NoOp
    );
    let b = go(&wf(30, "durable"), r2_arn, true).unwrap();
    assert_eq!((b.action, b.version), (PlanAction::Update, 2));
    let ver = || {
        api.get_alias(&a.state_machine_arn, "live")
            .unwrap()
            .unwrap()
            .version
    };
    assert!(
        matches!(
            go(&wf(45, "durable"), r2_arn, false),
            Err(SfnError::CheckFailed(_))
        ) && ver() == 2
    );
    assert_eq!(
        go(&wf(30, "durable"), r2_arn, true).unwrap().action,
        PlanAction::Update
    );
    let c = go(&wf(45, "durable"), r2_arn, true).unwrap();
    assert_eq!((c.action, c.version, c.writes), (PlanAction::Update, 5, 3));
    let short_wf: WorkflowModel = serde_json::from_str(r#"{"name":"router","wf_class":"short","start":"done","wf_timeout_s":60,"steps":{"done":{"kind":"pass"}}}"#).unwrap();
    assert!(matches!(
        go(&short_wf, r1_arn, true),
        Err(SfnError::ImmutableTypeChange { .. })
    ));
    let mut miss = api.describe_state_machine("router").unwrap().unwrap();
    miss.arn = "arn:none".into();
    assert!(matches!(
        api.update_state_machine(&miss),
        Err(SfnError::NotFound(_))
    ));
    api.fail_on_publish.set(true);
    assert!(matches!(
        go(&wf(60, "durable"), r1_arn, true),
        Err(SfnError::ApiError(_))
    ));
    let errs = [
        SfnError::InvalidWorkflow("a".into()),
        SfnError::NotFound("b".into()),
        SfnError::ImmutableTypeChange {
            existing: "STANDARD".into(),
            desired: "EXPRESS".into(),
        },
        SfnError::ApiError("c".into()),
        SfnError::CheckFailed("d".into()),
        SfnError::Serialization("e".into()),
    ];
    assert!(errs.iter().all(|e| !e.to_string().is_empty()));
}
