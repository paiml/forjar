//! C-15/C-17 queue ledger: folds enqueue, merge and eject spans into a per-PR state and
//! reconciles it against queue snapshots, so a PR that is lost (left the queue without merging
//! or a logged ejection) trips the andon instead of vanishing silently.

use super::{violation, MqSpanEvent, MqViolation};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrState {
    Queued { hotfix: bool, seq: u64, at: u64 },
    Merged { at: u64 },
    Ejected { at: u64 },
}

#[derive(Debug, Default, Clone)]
pub(super) struct QueueLedger {
    prs: BTreeMap<String, BTreeMap<u64, PrState>>,
    last_lane_seq: BTreeMap<(String, bool), u64>,
    last_snapshot_at: BTreeMap<String, u64>,
}

impl QueueLedger {
    pub(super) fn last_snapshot_at(&self, repo: &str) -> Option<u64> {
        self.last_snapshot_at.get(repo).copied()
    }

    pub(super) fn observe(&mut self, event: &MqSpanEvent) -> Option<MqViolation> {
        match event {
            MqSpanEvent::PrEnqueued {
                repo,
                pr_number,
                priority_hotfix,
                enqueued_seq,
                at_unix_ms,
            } => self.enqueue(
                repo,
                *pr_number,
                *priority_hotfix,
                *enqueued_seq,
                *at_unix_ms,
            ),
            MqSpanEvent::PrMerged {
                repo,
                pr_number,
                priority_hotfix,
                enqueued_seq,
                at_unix_ms,
            } => self.merged(
                repo,
                *pr_number,
                *priority_hotfix,
                *enqueued_seq,
                *at_unix_ms,
            ),
            MqSpanEvent::PrEjected {
                repo,
                pr_number,
                reason,
                at_unix_ms,
            } => self.ejected(repo, *pr_number, reason, *at_unix_ms),
            MqSpanEvent::QueueSnapshot {
                repo,
                queued_prs,
                at_unix_ms,
            } => self.snapshot(repo, queued_prs, *at_unix_ms),
            _ => None,
        }
    }

    fn state(&self, repo: &str, pr: u64) -> Option<PrState> {
        self.prs.get(repo).and_then(|m| m.get(&pr)).copied()
    }

    fn set(&mut self, repo: &str, pr: u64, state: PrState) {
        self.prs
            .entry(repo.to_owned())
            .or_default()
            .insert(pr, state);
    }

    fn enqueue(
        &mut self,
        repo: &str,
        pr: u64,
        hotfix: bool,
        seq: u64,
        at: u64,
    ) -> Option<MqViolation> {
        if let Some(PrState::Merged { .. }) = self.state(repo, pr) {
            return Some(violation(
                "C-17",
                repo,
                format!("PR #{pr} enqueued again after it merged"),
            ));
        }
        self.set(repo, pr, PrState::Queued { hotfix, seq, at });
        None
    }

    fn merged(
        &mut self,
        repo: &str,
        pr: u64,
        hotfix: bool,
        seq: u64,
        at: u64,
    ) -> Option<MqViolation> {
        let prior = self.state(repo, pr);
        self.set(repo, pr, PrState::Merged { at });
        let found = match prior {
            Some(PrState::Merged { .. }) => Some(("C-17", format!("PR #{pr} merged more than once"))),
            None => Some(("C-17", format!("PR #{pr} merged with no enqueue span"))),
            Some(PrState::Ejected { .. }) => Some((
                "C-17",
                format!("PR #{pr} merged after ejection without re-enqueue"),
            )),
            Some(PrState::Queued { hotfix: h, seq: s, .. }) if (h, s) != (hotfix, seq) => Some((
                "C-15",
                format!(
                    "PR #{pr} merge span (hotfix {hotfix}, seq {seq}) != enqueue (hotfix {h}, seq {s})"
                ),
            )),
            Some(PrState::Queued { .. }) => self.fifo(repo, pr, hotfix, seq),
        };
        found.map(|(id, detail)| violation(id, repo, detail))
    }

    fn fifo(
        &mut self,
        repo: &str,
        pr: u64,
        hotfix: bool,
        seq: u64,
    ) -> Option<(&'static str, String)> {
        let key = (repo.to_owned(), hotfix);
        if let Some(&prev) = self.last_lane_seq.get(&key) {
            if seq <= prev {
                return Some((
                    "C-15",
                    format!("PR #{pr} seq {seq} merged out of FIFO order after seq {prev}"),
                ));
            }
        }
        self.last_lane_seq.insert(key, seq);
        None
    }

    fn ejected(&mut self, repo: &str, pr: u64, reason: &str, at: u64) -> Option<MqViolation> {
        let prior = self.state(repo, pr);
        if !matches!(prior, Some(PrState::Merged { .. })) {
            self.set(repo, pr, PrState::Ejected { at });
        }
        let detail = match prior {
            _ if reason.trim().is_empty() => format!("PR #{pr} ejected without a reason"),
            None => format!("PR #{pr} ejected with no enqueue span"),
            Some(PrState::Merged { .. }) => format!("PR #{pr} ejected after it merged"),
            Some(PrState::Queued { .. } | PrState::Ejected { .. }) => return None,
        };
        Some(violation("C-17", repo, detail))
    }

    fn snapshot(&mut self, repo: &str, queued: &[u64], at: u64) -> Option<MqViolation> {
        let newest = self.last_snapshot_at.entry(repo.to_owned()).or_insert(at);
        *newest = (*newest).max(at);
        let listed: BTreeSet<u64> = queued.iter().copied().collect();
        let mut problems = Vec::new();
        if listed.len() != queued.len() {
            problems.push(format!("snapshot lists a PR twice: {queued:?}"));
        }
        let (lost, terminal) = self.reconcile(repo, &listed, at);
        if !lost.is_empty() {
            problems.push(format!(
                "PRs {lost:?} lost: queued, neither merged nor ejected, absent from snapshot"
            ));
        }
        if !terminal.is_empty() {
            problems.push(format!(
                "PRs {terminal:?} merged or ejected yet still queued"
            ));
        }
        if problems.is_empty() {
            return None;
        }
        Some(violation(
            "C-17",
            repo,
            format!("queue snapshot at {at}: {}", problems.join("; ")),
        ))
    }

    /// PRs whose last transition is at or before `at` and disagree with the snapshot:
    /// (queued but not listed, terminal but listed). Later transitions postdate the snapshot.
    fn reconcile(&self, repo: &str, listed: &BTreeSet<u64>, at: u64) -> (Vec<u64>, Vec<u64>) {
        let mut lost = Vec::new();
        let mut terminal = Vec::new();
        for (&pr, &state) in self.prs.get(repo).into_iter().flatten() {
            match state {
                PrState::Queued { at: t, .. } if t <= at && !listed.contains(&pr) => lost.push(pr),
                PrState::Merged { at: t } | PrState::Ejected { at: t }
                    if t <= at && listed.contains(&pr) =>
                {
                    terminal.push(pr)
                }
                _ => {}
            }
        }
        (lost, terminal)
    }
}

#[cfg(test)]
#[path = "mq_monitor_ledger_tests.rs"]
mod tests;
