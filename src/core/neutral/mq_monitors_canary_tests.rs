use super::*;

const AGE: u64 = 1_000;

fn rerun(red: &str, rerun: &str, rerun_verdict: PrefixVerdict) -> Option<FlakeConfirmation> {
    Some(FlakeConfirmation {
        red_batch_sha: red.into(),
        rerun_sha: rerun.into(),
        rerun_verdict,
    })
}

fn bisect(
    batch_sha: &str,
    batch_prs: Vec<u64>,
    ejected_pr: Option<u64>,
    requeued_prs: Vec<u64>,
    flake_confirmation: Option<FlakeConfirmation>,
) -> MqSpanEvent {
    MqSpanEvent::BisectCompleted {
        repo: "r".into(),
        batch_sha: batch_sha.into(),
        batch_prs,
        ejected_pr,
        requeued_prs,
        flake_confirmation,
    }
}

fn snapshot(repo: &str, at_unix_ms: u64) -> MqSpanEvent {
    MqSpanEvent::QueueSnapshot {
        repo: repo.into(),
        queued_prs: vec![],
        at_unix_ms,
    }
}

fn c16_detail(mon: &mut MqContractMonitor, ev: &MqSpanEvent) -> String {
    let v = mon.observe(ev).unwrap_or_else(|| panic!("passed: {ev:?}"));
    assert_eq!(v.contract_id, "C-16", "{v}");
    v.detail
}

#[test]
fn seeded_violations_c14_to_c18_trip_repo_scoped_andon() {
    let results = run_mq_canary_suite();
    let ids: Vec<&str> = results.iter().map(|r| r.contract_id).collect();
    assert_eq!(
        ids,
        ["C-14", "C-15", "C-16", "C-16", "C-16", "C-17", "C-17", "C-18"]
    );
    for r in &results {
        assert!(r.tripped_andon, "{} failed to trip andon", r.contract_id);
        assert!(
            r.other_repo_unaffected,
            "{} leaked to sibling",
            r.contract_id
        );
    }
}

#[test]
fn repo_without_evidence_is_not_measured_and_cannot_merge() {
    let mut mon = MqContractMonitor::new(AGE);
    let unknown = mon.status("never-seen", 5_000);
    assert!(matches!(unknown, MqRepoStatus::NotMeasured(ref d) if d.contains("no queue snapshot")));
    assert!(!mon.merge_allowed("never-seen", 5_000));
    // Spans without a snapshot are still no reconciliation evidence.
    mon.observe(&MqSpanEvent::MergePushed {
        repo: "r".into(),
        pr_number: 1,
        tested_sha: "s".into(),
        pushed_sha: "s".into(),
    });
    assert!(!mon.merge_allowed("r", 5_000));

    assert!(mon.observe(&snapshot("r", 4_000)).is_none());
    assert_eq!(mon.status("r", 4_000), MqRepoStatus::Healthy);
    assert_eq!(mon.status("r", 5_000), MqRepoStatus::Healthy);
    // A dead collector stops sending snapshots: stale is not measured.
    assert!(
        matches!(mon.status("r", 5_001), MqRepoStatus::NotMeasured(ref d) if d.contains("older than"))
    );
    // A snapshot dated after now is not evidence either.
    assert!(
        matches!(mon.status("r", 3_999), MqRepoStatus::NotMeasured(ref d) if d.contains("after now"))
    );
    // A late, older snapshot never moves freshness backwards.
    mon.observe(&snapshot("r", 10));
    assert_eq!(mon.status("r", 4_500), MqRepoStatus::Healthy);
}

#[test]
fn collector_down_blocks_until_logged_clear_and_fresh_snapshot() {
    let mut mon = MqContractMonitor::new(AGE);
    mon.observe(&snapshot("r", 100));
    assert!(mon
        .observe(&MqSpanEvent::CollectorDown {
            repo: "r".into(),
            detail: "otel exporter 503".into(),
        })
        .is_none());
    mon.observe(&snapshot("r", 200));
    assert!(
        matches!(mon.status("r", 200), MqRepoStatus::NotMeasured(ref d) if d.contains("otel exporter 503"))
    );
    assert!(mon.violations("r").is_empty());
    mon.clear_andon("r", "noahgift", "collector restarted")
        .expect("clear collector outage");
    assert_eq!(
        mon.clear_log()[0].cleared_collector_down.as_deref(),
        Some("otel exporter 503")
    );
    assert!(mon.clear_log()[0].cleared_violations.is_empty());
    // The clear itself is not evidence; the snapshot is.
    assert!(!mon.merge_allowed("r", 5_000));
    mon.observe(&snapshot("r", 5_000));
    assert!(mon.merge_allowed("r", 5_000));
}

#[test]
fn c16_no_culprit_requeue_without_flake_confirmation_trips_andon() {
    for flake_confirmation in [
        None,
        rerun("sha1", "sha1", PrefixVerdict::Red),
        rerun("sha1", "sha1", PrefixVerdict::Inconclusive),
        rerun("sha1", "sha2", PrefixVerdict::Green),
        rerun("sha2", "sha1", PrefixVerdict::Green),
        // A green re-run of some other commit does not confirm this batch was a flake.
        rerun("other", "other", PrefixVerdict::Green),
    ] {
        let mut mon = MqContractMonitor::new(AGE);
        let ev = bisect("sha1", vec![1, 2], None, vec![1, 2], flake_confirmation);
        assert!(c16_detail(&mut mon, &ev).contains("without a green re-run"));
        assert_eq!(mon.status("r", 0), MqRepoStatus::Halted);
    }
}

#[test]
fn c16_flake_confirmation_is_bound_to_batch_and_spent_once() {
    let mut mon = MqContractMonitor::new(AGE);
    let ok = bisect(
        "sha1",
        vec![1, 2],
        None,
        vec![1, 2],
        rerun("sha1", "sha1", PrefixVerdict::Green),
    );
    assert!(mon.observe(&ok).is_none());
    // Replaying the same confirmation for another requeue of the same batch.
    assert!(c16_detail(&mut mon, &ok).contains("already spent"));
    // A different batch commit needs its own confirmation.
    let other = bisect(
        "sha3",
        vec![1, 2],
        None,
        vec![1, 2],
        rerun("sha3", "sha3", PrefixVerdict::Green),
    );
    assert!(mon.observe(&other).is_none());
    // Same batch SHA in another repo is a different batch.
    let mut sibling = other.clone();
    if let MqSpanEvent::BisectCompleted { repo, .. } = &mut sibling {
        *repo = "r2".into();
    }
    assert!(mon.observe(&sibling).is_none());
}

#[test]
fn c16_guards_blank_sha_empty_duplicate_non_member_flaky_culprit_and_order() {
    let green = || rerun("b", "b", PrefixVerdict::Green);
    let cases = [
        (
            bisect(" ", vec![1, 2], Some(1), vec![2], None),
            "names no red batch commit",
        ),
        (
            bisect(
                "",
                vec![1],
                None,
                vec![1],
                rerun("", "", PrefixVerdict::Green),
            ),
            "names no red batch commit",
        ),
        (bisect("b", vec![], None, vec![], green()), "empty batch"),
        (
            bisect("b", vec![1, 1], Some(1), vec![], None),
            "duplicate PRs",
        ),
        (
            bisect("b", vec![1, 2], Some(99), vec![1, 2], None),
            "not in batch",
        ),
        (
            bisect("b", vec![1, 2], Some(1), vec![2], green()),
            "re-ran green",
        ),
        (
            bisect("b", vec![1, 2], None, vec![1], green()),
            "expected FIFO",
        ),
        (
            bisect("b", vec![1, 2, 3], Some(2), vec![3, 1], None),
            "expected FIFO",
        ),
    ];
    for (ev, want) in cases {
        let mut mon = MqContractMonitor::new(AGE);
        let detail = c16_detail(&mut mon, &ev);
        assert!(detail.contains(want), "{detail} lacks {want}");
    }
    // A real culprit with a red re-run (not a flake) is a valid ejection.
    let mut mon = MqContractMonitor::new(AGE);
    let ev = bisect(
        "b",
        vec![1, 2, 3],
        Some(2),
        vec![1, 3],
        rerun("b", "b", PrefixVerdict::Red),
    );
    assert!(mon.observe(&ev).is_none());
}

#[test]
fn c14_c18_blank_or_moved_sha_trips_and_clear_preserves_evidence() {
    let mut mon = MqContractMonitor::new(AGE);
    for (ev, id) in [
        (
            MqSpanEvent::MergePushed {
                repo: "r".into(),
                pr_number: 1,
                tested_sha: "  ".into(),
                pushed_sha: "  ".into(),
            },
            "C-14",
        ),
        (
            MqSpanEvent::MergePushed {
                repo: "r".into(),
                pr_number: 2,
                tested_sha: "a".into(),
                pushed_sha: "b".into(),
            },
            "C-14",
        ),
        (
            MqSpanEvent::BatchHeadCheck {
                repo: "r".into(),
                pr_number: 1,
                tested_head_sha: "".into(),
                live_head_sha: "".into(),
            },
            "C-18",
        ),
    ] {
        let v = mon.observe(&ev).expect("violation");
        assert_eq!(v.contract_id, id);
        assert!(!v.to_string().is_empty());
    }
    assert!(mon
        .observe(&MqSpanEvent::BatchHeadCheck {
            repo: "r".into(),
            pr_number: 3,
            tested_head_sha: "h".into(),
            live_head_sha: "h".into(),
        })
        .is_none());
    mon.observe(&snapshot("r", 10));
    assert_eq!(mon.status("r", 10), MqRepoStatus::Halted);
    let open = mon.violations("r").to_vec();
    assert_eq!(open.len(), 3);
    assert_eq!(
        mon.clear_andon("r", "", "fixed"),
        Err(AndonClearError::EmptyActor)
    );
    assert_eq!(
        mon.clear_andon("r", "noahgift", "   "),
        Err(AndonClearError::EmptyReason)
    );
    assert_eq!(
        mon.clear_andon("other", "noahgift", "fixed"),
        Err(AndonClearError::NotHalted("other".into()))
    );
    mon.clear_andon("r", " noahgift ", " reverted bad push ")
        .expect("clear");
    assert_eq!(mon.status("r", 10), MqRepoStatus::Healthy);
    let rec = &mon.clear_log()[0];
    assert_eq!(
        (rec.cleared_by.as_str(), rec.reason.as_str()),
        ("noahgift", "reverted bad push")
    );
    assert_eq!(rec.cleared_violations, open);
    assert_eq!(rec.cleared_collector_down, None);
    for err in [
        AndonClearError::EmptyActor,
        AndonClearError::EmptyReason,
        AndonClearError::NotHalted("r".into()),
    ] {
        assert!(!err.to_string().is_empty());
    }
}
