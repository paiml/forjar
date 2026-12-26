//! FJ-CODEBUILD-001 §4.3/§4.4: ApplyMode execution, retryability, and failure pair-keeping.

use super::{machine::*, machine_wave::attempt_prepared, machine_wave_record::*, *};
use crate::core::codegen::{dispatch_guarded as dg, ApplyMode::*};

#[test]
fn guarded_modes_retryability_and_pair_keeping() {
    let mut res = Resource {
        resource_type: ResourceType::IamRole,
        ..Default::default()
    };
    res.cloud.aws.aws_account = Some("111122223333".into());
    res.cloud.aws.aws_region = Some("us-east-1".into());
    let dir = tempfile::tempdir().unwrap();
    let cfg = ForjarConfig::default();
    let acfg = ApplyConfig {
        config: &cfg,
        state_dir: dir.path(),
        force: false,
        dry_run: false,
        machine_filter: None,
        resource_filter: None,
        tag_filter: None,
        group_filter: None,
        timeout_secs: None,
        force_unlock: false,
        progress: false,
        retry: 0,
        parallel: None,
        resource_timeout: None,
        rollback_on_failure: false,
        max_parallel: None,
        trace: false,
        run_id: None,
        refresh: false,
        force_tag: None,
    };
    let mk = dg::CREATE_MARKER;
    let prep = |r: &Resource, apply_mode| PreparedResource {
        change_idx: 0,
        resource_id: "r1".into(),
        resolved: r.clone(),
        use_copia: false,
        apply_mode,
    };
    let fp = |r: &Resource, md, out: Option<&str>| {
        let ch = PlannedChange {
            resource_id: "r1".into(),
            machine: "local".into(),
            resource_type: r.resource_type.clone(),
            action: PlanAction::Create,
            description: String::new(),
        };
        let p = prep(r, md);
        let output = out.map_or(Err(mk.into()), |s| {
            Ok(transport::ExecOutput {
                exit_code: 1,
                stdout: s.into(),
                stderr: mk.into(),
            })
        });
        let rec = Recorded {
            change: &ch,
            resource: r,
            prep: &p,
            duration: 0.1,
            output,
            executed_script: "",
        };
        let mut lock = state::new_lock("local", "localhost");
        let mut ctx = RecordCtx {
            lock: &mut lock,
            state_dir: acfg.state_dir,
            machine_name: "local",
            tripwire: false,
            failure_policy: &FailurePolicy::ContinueIndependent,
            timeout_secs: None,
        };
        let mut tr = tracer::TraceSession::start("t");
        let mut c = MachineCounters::default();
        let o = fail(&acfg, &rec, &mut ctx, &mut tr, "local", &mut c, mk);
        assert!(matches!(o, ResourceOutcome::Failed) && c.failed == 1);
        let d = lock.resources.shift_remove("r1").unwrap().details;
        let g = |k| d.get(k).and_then(|v| v.as_str()).map(str::to_string);
        (g("aws_account"), g("aws_region"))
    };
    let att =
        |r: &Resource, md| attempt_prepared(&acfg, &prep(r, md), &test_fixtures::local_machine());
    let pair = (Some("111122223333".into()), Some("us-east-1".into()));
    let none = (None, None);
    for (md, ret) in [(Unguarded, false), (Create, false), (Update, true)] {
        let a = att(&res, md);
        assert!(a.retryable == ret && a.script.is_empty());
        assert!(a.output.unwrap_err().contains(dg::GUARDED_APPLY_REFUSAL));
    }
    assert_eq!(fp(&res, Unguarded, Some(mk)), none);
    for b in [
        Some("AlreadyExists\n"),
        Some("no forjar-created: yes\n"),
        Some("forjar-created: yes extra\n"),
        None,
    ] {
        assert_eq!(fp(&res, Create, b), none);
    }
    let post = format!("{mk}\r\nfail\r\n");
    assert_eq!(fp(&res, Create, Some(&post)), pair);
    assert!(fp(&res, Update, None) == pair && fp(&res, Update, Some("fail\n")) == pair);
    let mut half = res.clone();
    half.cloud.aws.aws_account = Some(String::new());
    assert_eq!(fp(&half, Update, None), none);
    let mut ng = res.clone();
    ng.resource_type = ResourceType::Recipe;
    assert!(att(&ng, Create).retryable && fp(&ng, Update, None) == none);
}
