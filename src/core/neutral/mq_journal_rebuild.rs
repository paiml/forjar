//! FJ-SERVERLESS-001 M03b: merge-queue journal snapshot with canonical BLAKE3 integrity digest
//! and deterministic rebuild from [`ModelGitHub`] (labels, unlabels, open PRs, refs, and
//! labeled-actor audit).
//!
//! Trust model: `load_or_rebuild_journal` always rebuilds from `ModelGitHub` and treats the
//! sealed journal as a consistency witness rather than an unverified cache, so resealed N22
//! hotfix forgeries, allow-list removals, head moves, and stale bases can never bypass gates.

use crate::core::neutral::model_github::{ModelEvent, ModelGitHub, ModelGitHubError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Label marking a PR as queued for merge.
pub const QUEUE_LABEL: &str = "merge-queue";
/// Label requesting hotfix priority (authorized against `hotfix_actors`, N22).
pub const HOTFIX_LABEL: &str = "hotfix";

/// Rebuilt queue entry ordered by `(hotfix desc, labeled_seq asc, pr_number asc)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RebuiltEntry {
    pub pr_number: u64,
    pub head_sha: String,
    pub hotfix: bool,
    pub labeled_seq: u64,
    pub pmat_ticket: String,
}

/// Canonical queue state that can be snapshotted to a journal or rebuilt from GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RebuiltQueue {
    pub repo: String,
    pub base_ref: String,
    pub base_sha: String,
    pub entries: Vec<RebuiltEntry>,
    pub hotfix_denials: Vec<(u64, String)>,
}

fn feed_str(h: &mut blake3::Hasher, s: &str) {
    h.update(&(s.len() as u64).to_le_bytes());
    h.update(s.as_bytes());
}

fn queue_digest_hex(q: &RebuiltQueue) -> String {
    let mut h = blake3::Hasher::new();
    feed_str(&mut h, &q.repo);
    feed_str(&mut h, &q.base_ref);
    feed_str(&mut h, &q.base_sha);
    h.update(&(q.entries.len() as u64).to_le_bytes());
    for e in &q.entries {
        h.update(&e.pr_number.to_le_bytes());
        feed_str(&mut h, &e.head_sha);
        h.update(&[u8::from(e.hotfix)]);
        h.update(&e.labeled_seq.to_le_bytes());
        feed_str(&mut h, &e.pmat_ticket);
    }
    h.update(&(q.hotfix_denials.len() as u64).to_le_bytes());
    for (pr, actor) in &q.hotfix_denials {
        h.update(&pr.to_le_bytes());
        feed_str(&mut h, actor);
    }
    h.finalize().to_hex().to_string()
}

/// Integrity-checked journal envelope stored on disk or object store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalEnvelope {
    pub blake3_hex: String,
    pub queue: RebuiltQueue,
}

impl JournalEnvelope {
    /// Wrap `queue` with a deterministic length-prefixed canonical BLAKE3 digest.
    pub fn seal(queue: RebuiltQueue) -> Self {
        let blake3_hex = queue_digest_hex(&queue);
        Self { blake3_hex, queue }
    }

    /// Verify the envelope's BLAKE3 digest against its canonical payload.
    pub fn verify(&self) -> bool {
        queue_digest_hex(&self.queue) == self.blake3_hex
    }
}

/// Provenance of the loaded queue state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebuildSource {
    Journal,
    RebuiltFromGitHub { reason: String },
}

/// Typed errors for M03b journal rebuild.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RebuildError {
    GitHub(ModelGitHubError),
}

impl From<ModelGitHubError> for RebuildError {
    fn from(err: ModelGitHubError) -> Self {
        Self::GitHub(err)
    }
}

impl fmt::Display for RebuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GitHub(e) => write!(f, "github model error during rebuild: {e}"),
        }
    }
}

impl std::error::Error for RebuildError {}

/// Deterministically rebuild merge-queue state from `ModelGitHub` refs, open PRs, labels,
/// and `pull_request.labeled`/`pull_request.unlabeled` audit events (enforcing N22).
pub fn rebuild_from_model_github(
    gh: &ModelGitHub,
    repo: &str,
    base_ref: &str,
    hotfix_actors: &[&str],
) -> Result<RebuiltQueue, RebuildError> {
    let base_sha = gh.get_ref(repo, base_ref)?.to_owned();
    let allowed: BTreeSet<String> = hotfix_actors
        .iter()
        .map(|a| a.trim().to_ascii_lowercase())
        .filter(|a| !a.is_empty())
        .collect();
    let (queue_seqs, hotfix_requesters) = index_label_events(gh, repo);
    let mut entries = Vec::new();
    let mut hotfix_denials = Vec::new();

    for pr in gh.list_open_prs(repo)? {
        if pr.base_ref != base_ref || !pr.labels.contains(QUEUE_LABEL) {
            continue;
        }
        let Some(ticket) = pr
            .pmat_ticket
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        else {
            continue;
        };
        let hotfix = resolve_hotfix(
            pr.number,
            pr.labels.contains(HOTFIX_LABEL),
            hotfix_requesters.get(&pr.number).map(String::as_str),
            &allowed,
            &mut hotfix_denials,
        );
        let labeled_seq = labeled_seq_for(&queue_seqs, pr.number);
        entries.push(RebuiltEntry {
            pr_number: pr.number,
            head_sha: pr.head_sha.clone(),
            hotfix,
            labeled_seq,
            pmat_ticket: ticket.to_owned(),
        });
    }
    sort_rebuilt_entries(&mut entries);
    hotfix_denials.sort();
    Ok(RebuiltQueue {
        repo: repo.to_owned(),
        base_ref: base_ref.to_owned(),
        base_sha,
        entries,
        hotfix_denials,
    })
}

/// Return the logged `labeled_seq` for `pr`, defaulting to `u64::MAX` for PRs labeled before
/// the event log began so they sort deterministically after logged entries (tied by `pr_number`).
fn labeled_seq_for(queue_seqs: &BTreeMap<u64, u64>, pr: u64) -> u64 {
    queue_seqs.get(&pr).copied().unwrap_or(u64::MAX)
}

fn sort_rebuilt_entries(entries: &mut [RebuiltEntry]) {
    entries.sort_by_key(|e| (!e.hotfix, e.labeled_seq, e.pr_number));
}

fn index_label_events(gh: &ModelGitHub, repo: &str) -> (BTreeMap<u64, u64>, BTreeMap<u64, String>) {
    index_label_event_slice(gh.events(), repo)
}

fn index_label_event_slice(
    events: &[ModelEvent],
    repo: &str,
) -> (BTreeMap<u64, u64>, BTreeMap<u64, String>) {
    let mut queue_seqs = BTreeMap::new();
    let mut hotfix_requesters = BTreeMap::new();
    for ev in events {
        if ev.repo != repo {
            continue;
        }
        let Some((pr_str, label)) = ev.subject.strip_prefix('#').and_then(|s| s.split_once(':'))
        else {
            continue;
        };
        let Ok(pr_num) = pr_str.parse::<u64>() else {
            continue;
        };
        // First-labeler-wins while the label remains applied; an explicit `unlabeled` clears
        // the slot so a subsequent re-label records the new seq/actor cleanly.
        match (ev.kind.as_str(), label) {
            ("pull_request.labeled", QUEUE_LABEL) => {
                queue_seqs.entry(pr_num).or_insert(ev.seq);
            }
            ("pull_request.unlabeled", QUEUE_LABEL) => {
                queue_seqs.remove(&pr_num);
            }
            ("pull_request.labeled", HOTFIX_LABEL) => {
                hotfix_requesters
                    .entry(pr_num)
                    .or_insert_with(|| ev.actor.clone());
            }
            ("pull_request.unlabeled", HOTFIX_LABEL) => {
                hotfix_requesters.remove(&pr_num);
            }
            _ => {}
        }
    }
    (queue_seqs, hotfix_requesters)
}

fn resolve_hotfix(
    pr_number: u64,
    has_label: bool,
    actor: Option<&str>,
    allowed: &BTreeSet<String>,
    denials: &mut Vec<(u64, String)>,
) -> bool {
    if !has_label {
        return false;
    }
    let norm = actor.map(|a| a.trim().to_ascii_lowercase());
    match norm {
        Some(a) if allowed.contains(&a) => true,
        Some(a) if !a.is_empty() => {
            denials.push((pr_number, a));
            false
        }
        _ => {
            denials.push((pr_number, "<unknown>".to_owned()));
            false
        }
    }
}

/// Rebuild the authoritative queue from `ModelGitHub` and verify `raw_journal` as a consistency
/// witness. Always returns the freshly rebuilt queue; returns [`RebuildSource::Journal`] iff the
/// journal's BLAKE3 digest is valid and its payload matches the rebuild, otherwise
/// [`RebuildSource::RebuiltFromGitHub`] with the divergence reason.
pub fn load_or_rebuild_journal(
    raw_journal: Option<&str>,
    gh: &ModelGitHub,
    repo: &str,
    base_ref: &str,
    hotfix_actors: &[&str],
) -> Result<(RebuiltQueue, RebuildSource), RebuildError> {
    let rebuilt = rebuild_from_model_github(gh, repo, base_ref, hotfix_actors)?;
    let reason = match raw_journal.map(serde_json::from_str::<JournalEnvelope>) {
        None => "journal missing/deleted",
        Some(Err(_)) => "journal corrupt JSON",
        Some(Ok(env)) if !env.verify() => "journal blake3 digest mismatch",
        Some(Ok(env)) if env.queue.base_sha != rebuilt.base_sha => "journal base_sha moved",
        Some(Ok(env)) if env.queue != rebuilt => "journal entries diverge from GitHub",
        Some(Ok(_)) => return Ok((rebuilt, RebuildSource::Journal)),
    };
    Ok((
        rebuilt,
        RebuildSource::RebuiltFromGitHub {
            reason: reason.to_owned(),
        },
    ))
}

#[cfg(test)]
#[path = "mq_journal_rebuild_tests.rs"]
mod tests;
