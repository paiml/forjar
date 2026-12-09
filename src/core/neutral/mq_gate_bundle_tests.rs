use super::*;
use crate::core::neutral::mq_rollout_gate::RolloutStage;
use crate::core::neutral::mq_spec::DEFAULT_HOTFIX_ACTORS;
use crate::core::neutral::mq_state_types::{MqPriority, QuorumReceipt};
use crate::core::neutral::mq_throughput::BisectMode;
use crate::core::shacl::shapes_n18_n23::{parallel_prefix_merges_per_hour, RepoCiMetrics};

const VALID_MANIFEST: &str = r#"
version: "1.0"
name: fleet-merge-queue
resources:
  mq-events:
    type: queue
    provider: aws
    machine: localhost
    queue_name: gh-mq-events
    queue_ordered: true
    queue_dedup: message_id
    queue_encrypted: true
  merge-id:
    type: service_identity
    provider: aws
    machine: localhost
    identity_name: gh-merge
    identity_for: merge
  mq-train:
    type: workflow
    provider: aws
    machine: localhost
    wf_name: gh-mq-train
    wf_class: durable
    wf_identity: merge-id
  merges:
    type: merge_queue
    provider: aws
    machine: localhost
    mq_name: fleet-merge
    mq_repos: [paiml/forjar]
    mq_events: mq-events
    mq_workflow: mq-train
    mq_identity: merge-id
    mq_merge_as: app
    mq_required_checks: [ci/test, ci/lint]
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

struct Fixture {
    spans: Vec<MergeSpan>,
    order: Vec<MergeOrderRecord>,
    bisects: Vec<BisectRecord>,
    queued: Vec<u64>,
    outcomes: Vec<(u64, PrOutcome)>,
    freshness: Vec<BatchFreshnessSpan>,
    entries: Vec<MqEntry>,
    rollout: RolloutObservation,
}

impl Fixture {
    fn valid(stage: RolloutStage, repos_active: usize) -> Self {
        let metrics = RepoCiMetrics {
            repo: "paiml/forjar".into(),
            check_wall_minutes: 10.0,
            pr_failure_rate: 0.05,
        };
        let pred = parallel_prefix_merges_per_hour(&metrics, 4, 2);
        Self {
            spans: vec![MergeSpan {
                repo: "paiml/forjar".into(),
                new_base_sha: "sha-merged".into(),
                tested_sha: "sha-merged".into(),
                all_required_checks_green: true,
            }],
            order: vec![
                MergeOrderRecord {
                    repo: "paiml/forjar".into(),
                    pr_number: 1,
                    priority: MqPriority::Normal,
                    enqueued_seq: 1,
                },
                MergeOrderRecord {
                    repo: "paiml/forjar".into(),
                    pr_number: 2,
                    priority: MqPriority::Normal,
                    enqueued_seq: 2,
                },
            ],
            bisects: vec![BisectRecord {
                batch_prs: vec![10, 11, 12],
                first_failing_pr: 11,
                mode: BisectMode::ParallelPrefix,
                rounds: 1,
                runs: 2,
                ejected_culprit: Some(11),
                requeued_prs: vec![10, 12],
            }],
            queued: vec![1, 2],
            outcomes: vec![(1, PrOutcome::MergedOnce), (2, PrOutcome::MergedOnce)],
            freshness: vec![BatchFreshnessSpan {
                base_parent_sha: "b0".into(),
                observed_base_at_merge: "b0".into(),
                pr_heads: vec![(1, "h1".into(), "h1".into())],
            }],
            entries: vec![MqEntry {
                pr_number: 1,
                head_sha: "h1".into(),
                priority: MqPriority::Normal,
                enqueued_seq: 1,
                pmat_ticket: Some("PMAT-1834".into()),
                receipt: Some(QuorumReceipt {
                    reviewed_sha: "h1".into(),
                    lane_models: vec!["haiku".into(), "sonnet".into(), "opus".into()],
                    author_model: "gemini-4-neon-high".into(),
                    waived: false,
                }),
            }],
            rollout: RolloutObservation {
                stage,
                repos_active,
                measured_merges_per_hour: pred * 0.95,
                api_calls_per_hour: 100,
                baseline_api_calls_per_hour: 500,
                c14_violations: 0,
                c17_violations: 0,
                repo_metrics: metrics,
                batch_size: 4,
                speculation_depth: 2,
            },
        }
    }

    fn bundle<'a>(&'a self, yaml: &'a str) -> MqEvidenceBundle<'a> {
        MqEvidenceBundle {
            manifest_yaml: yaml,
            allowed_hotfix_actors: DEFAULT_HOTFIX_ACTORS,
            merge_spans: &self.spans,
            merge_order: &self.order,
            bisect_records: &self.bisects,
            queued_prs: &self.queued,
            pr_outcomes: &self.outcomes,
            freshness_spans: &self.freshness,
            admitted_entries: &self.entries,
            rollout: self.rollout.clone(),
            min_throughput_ratio: 0.85,
        }
    }
}

#[test]
fn valid_bundle_advances_completes_and_allows_empty_bisect_records() {
    for clear_bisects in [false, true] {
        let mut f = Fixture::valid(RolloutStage::Sandbox, 1);
        if clear_bisects {
            f.bisects.clear();
        }
        let v = evaluate_mq_gate_bundle(&f.bundle(VALID_MANIFEST));
        assert!(v.is_passing());
        assert!(v.manifest_error.is_none() && v.contract_violations.is_empty());
        assert!(matches!(
            v.rollout_decision,
            RolloutDecision::Advance {
                next_stage: RolloutStage::SingleRepo,
                ..
            }
        ));

        let mut f_final = Fixture::valid(RolloutStage::FleetEight, 8);
        if clear_bisects {
            f_final.bisects.clear();
        }
        let v_final = evaluate_mq_gate_bundle(&f_final.bundle(VALID_MANIFEST));
        assert!(v_final.is_passing());
        assert!(matches!(
            v_final.rollout_decision,
            RolloutDecision::Complete { .. }
        ));
    }
}

#[test]
fn manifest_and_each_contract_failure_force_halt_without_short_circuiting() {
    // Bad manifests (NonDurableWorkflow, YamlParse, NoMergeQueueDeclared, InvalidResourceSpec)
    // halt without short-circuiting contract or rollout evaluation
    let bad_yaml = VALID_MANIFEST.replace("wf_class: durable", "wf_class: short");
    assert_ne!(
        bad_yaml, VALID_MANIFEST,
        "fixture must contain wf_class: durable"
    );
    let f = Fixture::valid(RolloutStage::Sandbox, 1);
    let v_man = evaluate_mq_gate_bundle(&f.bundle(&bad_yaml));
    assert!(!v_man.is_passing());
    assert!(v_man.contract_violations.is_empty());
    assert!(matches!(
        v_man.manifest_error,
        Some(MqManifestError::NonDurableWorkflow { .. })
    ));
    assert!(matches!(
        v_man.rollout_decision,
        RolloutDecision::Halt { ref reasons } if reasons.iter().any(|r| r.contains("manifest:"))
    ));

    // Combine YamlParse + seeded C-14 contract violation to pin no short-circuiting
    let mut f_c14 = Fixture::valid(RolloutStage::Sandbox, 1);
    f_c14.spans[0].tested_sha = "wrong".into();
    let v_yaml = evaluate_mq_gate_bundle(&f_c14.bundle("resources: [unclosed"));
    assert!(!v_yaml.is_passing());
    assert!(matches!(
        v_yaml.manifest_error,
        Some(MqManifestError::YamlParse(_))
    ));
    assert!(v_yaml
        .contract_violations
        .iter()
        .any(|c| c.id == MqContractId::C14));
    assert!(matches!(
        v_yaml.rollout_decision,
        RolloutDecision::Halt { ref reasons }
            if reasons.iter().any(|r| r.contains("manifest:"))
                && reasons.iter().any(|r| r.contains("C-14"))
    ));

    // Combine NoMergeQueueDeclared + seeded C-14 violation to pin no short-circuiting
    let v_no_mq = evaluate_mq_gate_bundle(
        &f_c14.bundle("resources:\n  logs:\n    type: log_sink\n    log_name: x\n"),
    );
    assert!(!v_no_mq.is_passing());
    assert_eq!(
        v_no_mq.manifest_error,
        Some(MqManifestError::NoMergeQueueDeclared)
    );
    assert!(v_no_mq
        .contract_violations
        .iter()
        .any(|c| c.id == MqContractId::C14));
    assert!(matches!(
        v_no_mq.rollout_decision,
        RolloutDecision::Halt { ref reasons }
            if reasons.iter().any(|r| r.contains("manifest:"))
                && reasons.iter().any(|r| r.contains("C-14"))
    ));

    // Combine InvalidResourceSpec + seeded C-14 violation to pin no short-circuiting
    let bad_key = VALID_MANIFEST.replace("mq_flake_retries: 1", "mq_bogus_key: 1");
    assert_ne!(
        bad_key, VALID_MANIFEST,
        "fixture must contain mq_flake_retries: 1"
    );
    let v_key = evaluate_mq_gate_bundle(&f_c14.bundle(&bad_key));
    assert!(!v_key.is_passing());
    assert!(matches!(
        v_key.manifest_error,
        Some(MqManifestError::InvalidResourceSpec { ref resource, ref kind, .. })
            if resource == "merges" && kind == "merge_queue"
    ));
    assert!(v_key
        .contract_violations
        .iter()
        .any(|c| c.id == MqContractId::C14));
    assert!(matches!(
        v_key.rollout_decision,
        RolloutDecision::Halt { ref reasons }
            if reasons.iter().any(|r| r.contains("manifest:"))
                && reasons.iter().any(|r| r.contains("C-14"))
    ));

    // Each contract C-14..C-18 and C-25 (including every empty required slice) independently halts
    let mut f14_empty = Fixture::valid(RolloutStage::Sandbox, 1);
    f14_empty.spans.clear();
    let mut f14 = Fixture::valid(RolloutStage::Sandbox, 1);
    f14.spans[0].tested_sha = "wrong".into();
    let mut f15_empty = Fixture::valid(RolloutStage::Sandbox, 1);
    f15_empty.order.clear();
    let mut f15_order = Fixture::valid(RolloutStage::Sandbox, 1);
    f15_order.order[1].enqueued_seq = 0;
    let mut f16 = Fixture::valid(RolloutStage::Sandbox, 1);
    let mut bad_bisect = f16.bisects[0].clone();
    bad_bisect.ejected_culprit = Some(10);
    // Valid first record + invalid second record verifies the loop checks every bisect entry
    f16.bisects.push(bad_bisect);
    let mut f17_empty = Fixture::valid(RolloutStage::Sandbox, 1);
    f17_empty.queued.clear();
    let mut f17_empty_outcomes = Fixture::valid(RolloutStage::Sandbox, 1);
    f17_empty_outcomes.outcomes.clear();
    let mut f17_drop = Fixture::valid(RolloutStage::Sandbox, 1);
    f17_drop.outcomes.pop();
    let mut f18_empty = Fixture::valid(RolloutStage::Sandbox, 1);
    f18_empty.freshness.clear();
    let mut f18 = Fixture::valid(RolloutStage::Sandbox, 1);
    f18.freshness[0].pr_heads[0].2 = "moved".into();
    let mut f25_empty = Fixture::valid(RolloutStage::Sandbox, 1);
    f25_empty.entries.clear();
    let mut f25_bad = Fixture::valid(RolloutStage::Sandbox, 1);
    f25_bad.entries[0].pmat_ticket = None;

    for (fx, expected_id, detail_needle) in [
        (f14_empty, MqContractId::C14, "no merge spans recorded"),
        (f14, MqContractId::C14, "merged sha-merged != tested wrong"),
        (
            f15_empty,
            MqContractId::C15,
            "no merge order records recorded",
        ),
        (f15_order, MqContractId::C15, "seq 0 <= prior seq 1"),
        (f16, MqContractId::C16, "ejected Some(10)"),
        (f17_empty, MqContractId::C17, "no queued PRs recorded"),
        (f17_empty_outcomes, MqContractId::C17, "outcome PR set {}"),
        (f17_drop, MqContractId::C17, "outcome PR set {1}"),
        (
            f18_empty,
            MqContractId::C18,
            "no batch freshness spans recorded",
        ),
        (
            f18,
            MqContractId::C18,
            "batch 0 PR #1 built 'h1' != observed 'moved'",
        ),
        (f25_empty, MqContractId::C25, "no admitted entries recorded"),
        (f25_bad, MqContractId::C25, "missing Pmat-Ticket"),
    ] {
        let v = evaluate_mq_gate_bundle(&fx.bundle(VALID_MANIFEST));
        assert!(!v.is_passing());
        assert!(
            v.contract_violations
                .iter()
                .any(|c| c.id == expected_id && c.detail.contains(detail_needle)),
            "expected ({expected_id:?}, '{detail_needle}') in {:?}",
            v.contract_violations
        );
        assert!(matches!(v.rollout_decision, RolloutDecision::Halt { .. }));
    }

    // Multi-fault accumulation: manifest + C-14 + C-17 + raw rollout Halt reasons all combined
    let mut multi = Fixture::valid(RolloutStage::Sandbox, 1);
    multi.spans[0].tested_sha = "mismatch".into();
    multi.outcomes.pop();
    multi.rollout.c14_violations = 1;
    let v_multi = evaluate_mq_gate_bundle(&multi.bundle(&bad_yaml));
    assert!(v_multi.manifest_error.is_some());
    let c14_v = v_multi
        .contract_violations
        .iter()
        .find(|c| c.id == MqContractId::C14)
        .expect("C-14 violation");
    let c17_v = v_multi
        .contract_violations
        .iter()
        .find(|c| c.id == MqContractId::C17)
        .expect("C-17 violation");
    assert!(matches!(
        v_multi.rollout_decision,
        RolloutDecision::Halt { ref reasons }
            if reasons.iter().any(|r| r.contains("manifest:"))
                && reasons.iter().any(|r| r == &c14_v.to_string())
                && reasons.iter().any(|r| r == &c17_v.to_string())
                && reasons.iter().any(|r| r.contains("C-14 red (1 violations)"))
    ));
}

#[test]
fn clean_manifest_and_contracts_respect_rollout_hold_and_raw_halt() {
    let mut f_hold = Fixture::valid(RolloutStage::Sandbox, 1);
    f_hold.rollout.baseline_api_calls_per_hour = 0;
    let v_hold = evaluate_mq_gate_bundle(&f_hold.bundle(VALID_MANIFEST));
    assert!(!v_hold.is_passing());
    assert!(v_hold.manifest_error.is_none() && v_hold.contract_violations.is_empty());
    assert!(matches!(
        v_hold.rollout_decision,
        RolloutDecision::Hold { .. }
    ));

    let mut f_raw_halt = Fixture::valid(RolloutStage::Sandbox, 1);
    f_raw_halt.rollout.c14_violations = 1;
    let v_raw = evaluate_mq_gate_bundle(&f_raw_halt.bundle(VALID_MANIFEST));
    assert!(!v_raw.is_passing());
    assert_eq!(
        v_raw.rollout_decision,
        RolloutDecision::Halt {
            reasons: vec!["C-14 red (1 violations)".into()]
        }
    );
}
