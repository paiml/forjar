use super::*;

const SPEC_YAML: &str = r#"
mq_name: fleet-merge
mq_repos: [paiml/aprender, paiml/forjar]
mq_events: mq-events
mq_workflow: mq-train
mq_identity: merge-id
mq_merge_as: app
mq_required_checks: [ci/test, ci/lint, ci/comply]
mq_entry: {label: merge-queue, min_approvals: 1, receipt: prah-quorum, receipt_bound_to: head_sha, trailer: Pmat-Ticket}
mq_priorities: [hotfix, normal]
mq_hotfix_actors: [arbiter-cop, noahgift]
mq_batch_max: 8
mq_speculation_depth: 2
mq_bisect: parallel_prefix
mq_check_timeout_s: 1800
mq_flake_retries: 1
mq_method: fast_forward_tested_commit
"#;

fn valid_ctx() -> MqWiringContext<'static> {
    MqWiringContext {
        identity_for: Some("merge"),
        events_queue_ordered: Some(true),
        allowed_hotfix_actors: DEFAULT_HOTFIX_ACTORS,
    }
}

fn valid_spec() -> MergeQueueSpec {
    parse_merge_queue_yaml(SPEC_YAML).expect("spec YAML must parse")
}

fn assert_violation(
    spec: &MergeQueueSpec,
    ctx: &MqWiringContext<'_>,
    shape: MqShapeId,
    field: &'static str,
) {
    let vs = validate_merge_queue_shapes(spec, ctx);
    assert!(
        vs.iter().any(|v| v.shape == shape && v.field == field),
        "expected ({shape}, {field}), got {vs:?}"
    );
}

#[test]
fn valid_spec_yaml_passes_all_shapes_and_unknown_key_is_refused() {
    let mut spec = valid_spec();
    assert!(validate_merge_queue_shapes(&spec, &valid_ctx()).is_empty());

    // Optional speculation_depth omitted, binary bisect, and inclusive N18/N19 bounds all pass
    spec.mq_speculation_depth = None;
    spec.mq_bisect = Some("binary".into());
    assert!(validate_merge_queue_shapes(&spec, &valid_ctx()).is_empty());
    for (t, b, d) in [
        (1, 1, 1),
        (
            MAX_CHECK_TIMEOUT_SECS,
            MAX_BATCH_SIZE,
            MAX_SPECULATION_DEPTH,
        ),
    ] {
        let mut edge = valid_spec();
        edge.mq_check_timeout_s = Some(t);
        edge.mq_batch_max = Some(b);
        edge.mq_speculation_depth = Some(d);
        assert!(validate_merge_queue_shapes(&edge, &valid_ctx()).is_empty());
    }

    // deny_unknown_fields refuses misspelt keys
    let bad_yaml = format!("{SPEC_YAML}mq_typo: 1\n");
    assert!(parse_merge_queue_yaml(&bad_yaml).is_err());
    let bad_entry = SPEC_YAML.replace("trailer: Pmat-Ticket", "trailer: Pmat-Ticket, extra: 1");
    assert!(parse_merge_queue_yaml(&bad_entry).is_err());
}

#[test]
fn n18_and_n19_reject_every_bad_fixture_and_format_display() {
    let ctx = valid_ctx();

    // N18: empty checks, whitespace check, missing/zero/over-7200 timeout
    let mut s = valid_spec();
    s.mq_required_checks.clear();
    assert_violation(&s, &ctx, MqShapeId::N18, "mq_required_checks");
    let mut s = valid_spec();
    s.mq_required_checks = vec!["ci/test".into(), "ci lint".into()];
    assert_violation(&s, &ctx, MqShapeId::N18, "mq_required_checks");
    let mut s = valid_spec();
    s.mq_required_checks = vec!["".into()];
    assert_violation(&s, &ctx, MqShapeId::N18, "mq_required_checks");
    for bad_t in [None, Some(0), Some(MAX_CHECK_TIMEOUT_SECS + 1)] {
        let mut s = valid_spec();
        s.mq_check_timeout_s = bad_t;
        assert_violation(&s, &ctx, MqShapeId::N18, "mq_check_timeout_s");
    }

    // N19: batch_max None/0/17, speculation_depth 0/5, bisect missing/unknown
    for bad_b in [None, Some(0), Some(MAX_BATCH_SIZE + 1)] {
        let mut s = valid_spec();
        s.mq_batch_max = bad_b;
        assert_violation(&s, &ctx, MqShapeId::N19, "mq_batch_max");
    }
    for bad_d in [Some(0), Some(MAX_SPECULATION_DEPTH + 1)] {
        let mut s = valid_spec();
        s.mq_speculation_depth = bad_d;
        assert_violation(&s, &ctx, MqShapeId::N19, "mq_speculation_depth");
    }
    for bad_bi in [None, Some("linear")] {
        let mut s = valid_spec();
        s.mq_bisect = bad_bi.map(str::to_owned);
        assert_violation(&s, &ctx, MqShapeId::N19, "mq_bisect");
    }

    let mut bad_bi_spec = valid_spec();
    bad_bi_spec.mq_bisect = Some("linear".into());
    let vs = validate_merge_queue_shapes(&bad_bi_spec, &ctx);
    assert_eq!(vs.len(), 1);
    assert_eq!((vs[0].shape, vs[0].field), (MqShapeId::N19, "mq_bisect"));
    assert_eq!(
        vs[0].to_string(),
        "N19_MqBatchCapped (mq_bisect): bisect must be 'parallel_prefix' or 'binary'"
    );
}

#[test]
fn n20_n21_n22_and_n23_reject_every_bad_fixture() {
    let ctx = valid_ctx();

    // N20: merge_as != app, blank identity or wrong identity_for, wrong method
    let mut s = valid_spec();
    s.mq_merge_as = Some("author".into());
    assert_violation(&s, &ctx, MqShapeId::N20, "mq_merge_as");
    let mut s = valid_spec();
    s.mq_identity = Some("  ".into());
    assert_violation(&s, &ctx, MqShapeId::N20, "mq_identity");
    for bad_id in [Some("function"), None] {
        let bad_id_ctx = MqWiringContext {
            identity_for: bad_id,
            ..ctx
        };
        assert_violation(&valid_spec(), &bad_id_ctx, MqShapeId::N20, "mq_identity");
    }
    let mut s = valid_spec();
    s.mq_method = Some("squash".into());
    assert_violation(&s, &ctx, MqShapeId::N20, "mq_method");

    // N21: blank events, unordered queue, polling interval present
    let mut s = valid_spec();
    s.mq_events = Some("  ".into());
    assert_violation(&s, &ctx, MqShapeId::N21, "mq_events");
    for bad_ord in [Some(false), None] {
        let unordered_ctx = MqWiringContext {
            events_queue_ordered: bad_ord,
            ..ctx
        };
        assert_violation(&valid_spec(), &unordered_ctx, MqShapeId::N21, "mq_events");
    }
    let mut s = valid_spec();
    s.mq_poll_interval_s = Some(60);
    assert_violation(&s, &ctx, MqShapeId::N21, "mq_poll_interval_s");

    // N22: empty or unknown priorities; empty, blank, or unlisted hotfix actors
    let mut s = valid_spec();
    s.mq_priorities.clear();
    assert_violation(&s, &ctx, MqShapeId::N22, "mq_priorities");
    let mut s = valid_spec();
    s.mq_priorities = vec!["urgent".into()];
    assert_violation(&s, &ctx, MqShapeId::N22, "mq_priorities");
    let mut s = valid_spec();
    s.mq_hotfix_actors.clear();
    assert_violation(&s, &ctx, MqShapeId::N22, "mq_hotfix_actors");
    // Blank entries in allowed_hotfix_actors never authorize blank mq_hotfix_actors
    let blank_allow_ctx = MqWiringContext {
        allowed_hotfix_actors: &["arbiter-cop", "   "],
        ..ctx
    };
    for bad_actor in ["rogue-bot", "   "] {
        let mut s = valid_spec();
        s.mq_hotfix_actors = vec!["arbiter-cop".into(), bad_actor.into()];
        assert_violation(&s, &blank_allow_ctx, MqShapeId::N22, "mq_hotfix_actors");
    }
    // Case/whitespace normalization allows operator actor in mixed case
    let mut mixed = valid_spec();
    mixed.mq_hotfix_actors = vec![" Arbiter-Cop ".into()];
    assert!(validate_merge_queue_shapes(&mixed, &ctx).is_empty());

    // N23: missing mq_entry, wrong receipt, wrong receipt_bound_to, wrong trailer
    let mut s = valid_spec();
    s.mq_entry = None;
    assert_violation(&s, &ctx, MqShapeId::N23, "mq_entry");
    let mut s = valid_spec();
    s.mq_entry.as_mut().expect("e").receipt = Some("self".into());
    assert_violation(&s, &ctx, MqShapeId::N23, "mq_entry.receipt");
    let mut s = valid_spec();
    s.mq_entry.as_mut().expect("e").receipt_bound_to = Some("pr_number".into());
    assert_violation(&s, &ctx, MqShapeId::N23, "mq_entry.receipt_bound_to");
    let mut s = valid_spec();
    s.mq_entry.as_mut().expect("e").trailer = Some("Signed-off-by".into());
    assert_violation(&s, &ctx, MqShapeId::N23, "mq_entry.trailer");

    // Display formatting for all 6 MqShapeId variants
    let names: Vec<String> = [
        MqShapeId::N18,
        MqShapeId::N19,
        MqShapeId::N20,
        MqShapeId::N21,
        MqShapeId::N22,
        MqShapeId::N23,
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    assert_eq!(
        names,
        vec![
            "N18_MqRequiredChecksDeclared",
            "N19_MqBatchCapped",
            "N20_MqMergeIdentityNotAuthor",
            "N21_MqEventFedNoPolling",
            "N22_MqHotfixActorsBounded",
            "N23_MqEntryReceiptBound",
        ]
    );
}

#[test]
fn rejects_duplicate_required_checks_priorities_and_hotfix_actors() {
    let ctx = valid_ctx();

    let mut dup_chk = valid_spec();
    dup_chk.mq_required_checks = vec!["ci/gate".into(), "ci/gate".into()];
    let v_chk = validate_merge_queue_shapes(&dup_chk, &ctx);
    assert_eq!(v_chk.len(), 1);
    assert_eq!(
        (v_chk[0].shape, v_chk[0].field),
        (MqShapeId::N18, "mq_required_checks")
    );
    assert!(v_chk[0].detail.contains("duplicates"));

    let mut dup_prio = valid_spec();
    dup_prio.mq_priorities = vec!["hotfix".into(), "hotfix".into()];
    let v_prio = validate_merge_queue_shapes(&dup_prio, &ctx);
    assert_eq!(v_prio.len(), 1);
    assert_eq!(
        (v_prio[0].shape, v_prio[0].field),
        (MqShapeId::N22, "mq_priorities")
    );
    assert!(v_prio[0].detail.contains("duplicates"));

    for actors in [
        vec!["arbiter-cop".into(), "arbiter-cop".into()],
        vec!["arbiter-cop".into(), " Arbiter-Cop ".into()],
    ] {
        let mut dup_act = valid_spec();
        dup_act.mq_hotfix_actors = actors;
        let v_act = validate_merge_queue_shapes(&dup_act, &ctx);
        assert_eq!(v_act.len(), 1);
        assert_eq!(
            (v_act[0].shape, v_act[0].field),
            (MqShapeId::N22, "mq_hotfix_actors")
        );
        assert!(v_act[0].detail.contains("duplicate actors"));
    }
}
