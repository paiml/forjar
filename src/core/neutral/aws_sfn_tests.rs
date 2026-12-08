use super::*;

fn wf(t: u32, cls: &str) -> WorkflowModel {
    let raw = format!(
        r#"{{"name":"router","wf_class":"{cls}","start":"dispatch","wf_timeout_s":300,"steps":{{"dispatch":{{"kind":"task","next":"route","catch":"dlq","retry_max":3,"timeout_s":{t}}},"route":{{"kind":"choice","next":"done","branches":["fanout","delay"]}},"fanout":{{"kind":"parallel","next":"done","branches":["notify"]}},"notify":{{"kind":"callback","next":"done"}},"delay":{{"kind":"wait","next":"done","timeout_s":5}},"dlq":{{"kind":"pass"}},"done":{{"kind":"pass"}}}}}}"#
    );
    serde_json::from_str(&raw).unwrap()
}

#[test]
fn golden_deterministic_asl_and_validation() {
    let got = serde_json::to_string(&render_asl(&wf(30, "durable")).unwrap()).unwrap();
    let expected = r#"{"Comment":"forjar: router","StartAt":"dispatch","States":{"delay":{"Next":"done","Seconds":5,"Type":"Wait"},"dispatch":{"Catch":[{"ErrorEquals":["States.ALL"],"Next":"dlq"}],"Next":"route","OutputPath":"$.Payload","Parameters":{"FunctionName":"dispatch","Payload.$":"$"},"Resource":"arn:aws:states:::lambda:invoke","Retry":[{"BackoffRate":2.0,"ErrorEquals":["States.ALL"],"IntervalSeconds":2,"MaxAttempts":3}],"TimeoutSeconds":30,"Type":"Task"},"dlq":{"End":true,"Type":"Pass"},"done":{"End":true,"Type":"Pass"},"fanout":{"Branches":[{"StartAt":"fanout::notify","States":{"fanout::notify":{"End":true,"Parameters":{"FunctionName":"notify","Payload":{"TaskToken.$":"$$.Task.Token","input.$":"$"}},"Resource":"arn:aws:states:::lambda:invoke.waitForTaskToken","Type":"Task"}}}],"Next":"done","Type":"Parallel"},"route":{"Choices":[{"Next":"fanout","StringEquals":"fanout","Variable":"$.branch"},{"Next":"delay","StringEquals":"delay","Variable":"$.branch"}],"Default":"done","Type":"Choice"}},"TimeoutSeconds":300}"#;
    assert_eq!(got, expected);
    assert!(matches!(
        render_asl(&wf(30, "short")),
        Err(SfnError::InvalidWorkflow(m)) if m.to_lowercase().contains("durable")
    ));
    let mut bw = wf(30, "durable");
    bw.steps.get_mut("delay").unwrap().timeout_s = None;
    assert!(matches!(
        render_asl(&bw),
        Err(SfnError::InvalidWorkflow(m)) if m.contains("timeout_s")
    ));
    let mut bad_branch = wf(30, "durable");
    bad_branch.steps.get_mut("notify").unwrap().catch = Some("dlq".into());
    assert!(matches!(
        render_asl(&bad_branch),
        Err(SfnError::InvalidWorkflow(m)) if m.contains("branch scope")
    ));
    let mut bad_bnext = wf(30, "durable");
    bad_bnext.steps.get_mut("notify").unwrap().next = Some("dlq".into());
    assert!(matches!(
        render_asl(&bad_bnext),
        Err(SfnError::InvalidWorkflow(m)) if m.contains("branch scope")
    ));
    for (desc, mut w) in [
        ("start", wf(30, "durable")),
        ("next", wf(30, "durable")),
        ("catch", wf(30, "durable")),
        ("choice", wf(30, "durable")),
    ] {
        match desc {
            "start" => w.start = "notify".into(),
            "next" => w.steps.get_mut("delay").unwrap().next = Some("notify".into()),
            "catch" => {
                w.steps.get_mut("dispatch").unwrap().catch = Some("notify".into());
                w.steps.remove("dlq");
            }
            _ => w
                .steps
                .get_mut("route")
                .unwrap()
                .branches
                .push("notify".into()),
        }
        assert!(
            matches!(render_asl(&w), Err(SfnError::InvalidWorkflow(m)) if desc == "start" || m.contains("parallel branch")),
            "inbound {desc} should fail"
        );
    }
    let mut bs = wf(30, "durable");
    bs.start = "missing".into();
    assert!(matches!(render_asl(&bs), Err(SfnError::InvalidWorkflow(_))));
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
    assert!(matches!(
        apply_sfn_pointer_last(&api, "", r1_arn, "live", &wf(30, "durable"), |_| Ok(())),
        Err(SfnError::InvalidWorkflow(_))
    ));
    let a = go(&wf(30, "durable"), r1_arn, true).unwrap();
    assert_eq!((a.action, a.version, a.writes), (PlanAction::Create, 1, 3));
    assert_eq!(
        go(&wf(30, "durable"), r1_arn, true).unwrap().action,
        PlanAction::NoOp
    );
    let b = go(&wf(30, "durable"), r2_arn, true).unwrap();
    assert_eq!((b.action, b.version), (PlanAction::Update, 2));
    // Out-of-band drift (definition mutated while stored hash stays stale) must trigger Update
    let mut drifted = api.describe_state_machine("router").unwrap().unwrap();
    drifted.definition = "{}".into();
    api.update_state_machine(&drifted).unwrap();
    assert_eq!(
        go(&wf(30, "durable"), r2_arn, true).unwrap().action,
        PlanAction::Update
    );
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
