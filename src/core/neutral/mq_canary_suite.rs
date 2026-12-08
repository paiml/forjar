//! M09 canary: one seeded violation per scenario must halt the target repo with its own
//! contract id, while a clean sibling repo (overlapping PR numbers, lower seqs) stays `Healthy`.

use super::{FlakeConfirmation, MqContractMonitor, MqRepoStatus, MqSpanEvent, PrefixVerdict};

/// Canary result for one contract scenario (M09).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanaryScenarioResult {
    pub contract_id: &'static str,
    pub tripped_andon: bool,
    pub other_repo_unaffected: bool,
}

const TARGET: &str = "paiml/sandbox-mq";
const SIBLING: &str = "paiml/other-repo";
const NOW_MS: u64 = 1_000;
const MAX_SNAPSHOT_AGE_MS: u64 = 60_000;

fn enqueue(pr_number: u64, enqueued_seq: u64, at_unix_ms: u64) -> MqSpanEvent {
    MqSpanEvent::PrEnqueued {
        repo: TARGET.into(),
        pr_number,
        priority_hotfix: false,
        enqueued_seq,
        at_unix_ms,
    }
}

fn merged(pr_number: u64, enqueued_seq: u64, at_unix_ms: u64) -> MqSpanEvent {
    MqSpanEvent::PrMerged {
        repo: TARGET.into(),
        pr_number,
        priority_hotfix: false,
        enqueued_seq,
        at_unix_ms,
    }
}

fn bisect(
    ejected_pr: Option<u64>,
    requeued_prs: Vec<u64>,
    flake: Option<(&str, PrefixVerdict)>,
) -> MqSpanEvent {
    MqSpanEvent::BisectCompleted {
        repo: TARGET.into(),
        batch_sha: "red-batch".into(),
        batch_prs: vec![10, 20, 30],
        ejected_pr,
        requeued_prs,
        flake_confirmation: flake.map(|(sha, rerun_verdict)| FlakeConfirmation {
            red_batch_sha: sha.into(),
            rerun_sha: sha.into(),
            rerun_verdict,
        }),
    }
}

fn scenarios() -> Vec<(&'static str, Vec<MqSpanEvent>)> {
    let green = PrefixVerdict::Green;
    vec![
        (
            "C-14",
            vec![MqSpanEvent::MergePushed {
                repo: TARGET.into(),
                pr_number: 1,
                tested_sha: "abc111".into(),
                pushed_sha: "def222".into(),
            }],
        ),
        (
            "C-15",
            vec![
                enqueue(3, 5, 1),
                enqueue(4, 2, 2),
                merged(3, 5, 3),
                merged(4, 2, 4),
            ],
        ),
        // Culprit ejected, survivors requeued out of FIFO order.
        ("C-16", vec![bisect(Some(20), vec![30, 10], None)]),
        // No culprit and no flake evidence.
        ("C-16", vec![bisect(None, vec![10, 20, 30], None)]),
        // No culprit, "flake" evidence is a green re-run of some other commit.
        (
            "C-16",
            vec![bisect(
                None,
                vec![10, 20, 30],
                Some(("other-commit", green)),
            )],
        ),
        // Merged twice.
        (
            "C-17",
            vec![enqueue(2, 1, 1), merged(2, 1, 2), merged(2, 1, 3)],
        ),
        // Lost: queued, never merged or ejected, gone from the queue.
        (
            "C-17",
            vec![
                enqueue(7, 1, 1),
                MqSpanEvent::QueueSnapshot {
                    repo: TARGET.into(),
                    queued_prs: vec![],
                    at_unix_ms: 5,
                },
            ],
        ),
        (
            "C-18",
            vec![MqSpanEvent::BatchHeadCheck {
                repo: TARGET.into(),
                pr_number: 5,
                tested_head_sha: "old-sha".into(),
                live_head_sha: "new-sha".into(),
            }],
        ),
    ]
}

/// Clean sibling traffic reusing PR #2 at a lower seq, ending in a fresh snapshot.
fn sibling_events() -> [MqSpanEvent; 4] {
    [
        MqSpanEvent::PrEnqueued {
            repo: SIBLING.into(),
            pr_number: 2,
            priority_hotfix: false,
            enqueued_seq: 0,
            at_unix_ms: 1,
        },
        MqSpanEvent::MergePushed {
            repo: SIBLING.into(),
            pr_number: 2,
            tested_sha: "ok".into(),
            pushed_sha: "ok".into(),
        },
        MqSpanEvent::PrMerged {
            repo: SIBLING.into(),
            pr_number: 2,
            priority_hotfix: false,
            enqueued_seq: 0,
            at_unix_ms: 2,
        },
        MqSpanEvent::QueueSnapshot {
            repo: SIBLING.into(),
            queued_prs: vec![],
            at_unix_ms: NOW_MS,
        },
    ]
}

/// Run seeded-violation canary scenarios for C-14 through C-18.
/// Interleaves clean sibling-repo events (with overlapping PR numbers and lower seqs)
/// to non-vacuously prove repo-scoped halting and per-repo state isolation: the sibling
/// must read `Healthy`, not merely "not halted".
pub fn run_mq_canary_suite() -> Vec<CanaryScenarioResult> {
    scenarios()
        .into_iter()
        .map(|(cid, events)| {
            let mut mon = MqContractMonitor::new(MAX_SNAPSHOT_AGE_MS);
            for ev in &events {
                mon.observe(ev);
            }
            let sib_clean = sibling_events().iter().all(|e| mon.observe(e).is_none());
            let tripped = mon.status(TARGET, NOW_MS) == MqRepoStatus::Halted
                && mon.violations(TARGET).iter().any(|v| v.contract_id == cid);
            CanaryScenarioResult {
                contract_id: cid,
                tripped_andon: tripped,
                other_repo_unaffected: sib_clean
                    && mon.merge_allowed(SIBLING, NOW_MS)
                    && mon.violations(SIBLING).is_empty(),
            }
        })
        .collect()
}
