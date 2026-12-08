//! FJ-SERVERLESS-001 M03b: merge-queue journal snapshot with BLAKE3 integrity digest and
//! deterministic rebuild from [`ModelGitHub`] (labels, unlabels, open PRs, refs, and
//! labeled-actor audit).
//!
//! Trust model: `load_or_rebuild_journal` always rebuilds from `ModelGitHub` and treats the
//! sealed journal as a consistency witness rather than an unverified cache, so resealed N22
//! hotfix forgeries, allow-list removals, head moves, and stale bases can never bypass gates.

use crate::core::neutral::model_github::{ModelGitHub, ModelGitHubError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Label marking a PR as queued for merge.
pub const QUEUE_LABEL: &str = "merge-queue";
/// Label requesting hotfix priority (authorized against `hotfix_actors`, N22).
pub const HOTFIX_LABEL: &str = "hotfix";

/// Rebuilt queue entry ordered by `(hotfix desc, labeled_seq asc, pr_number asc)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebuiltEntry {
    pub pr_number: u64,
    pub head_sha: String,
    pub hotfix: bool,
    pub labeled_seq: u64,
    pub pmat_ticket: String,
}

/// Canonical queue state that can be snapshotted to a journal or rebuilt from GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebuiltQueue {
    pub repo: String,
    pub base_ref: String,
    pub base_sha: String,
    pub entries: Vec<RebuiltEntry>,
    pub hotfix_denials: Vec<(u64, String)>,
}

/// Integrity-checked journal envelope stored on disk or object store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEnvelope {
    pub blake3_hex: String,
    pub queue: RebuiltQueue,
}

impl JournalEnvelope {
    /// Wrap `queue` with a canonical BLAKE3 digest.
    pub fn seal(queue: RebuiltQueue) -> Result<Self, RebuildError> {
        let payload =
            serde_json::to_string(&queue).map_err(|e| RebuildError::Serialize(e.to_string()))?;
        let blake3_hex = blake3::hash(payload.as_bytes()).to_hex().to_string();
        Ok(Self { blake3_hex, queue })
    }

    /// Verify the envelope's BLAKE3 digest against its serialized payload.
    pub fn verify(&self) -> bool {
        serde_json::to_string(&self.queue)
            .map(|p| blake3::hash(p.as_bytes()).to_hex().as_str() == self.blake3_hex)
            .unwrap_or(false)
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
    Serialize(String),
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
            Self::Serialize(m) => write!(f, "journal serialization error: {m}"),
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
    let mut queue_seqs = BTreeMap::new();
    let mut hotfix_requesters = BTreeMap::new();
    for ev in gh.events() {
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
        match (ev.kind.as_str(), label) {
            ("pull_request.labeled", QUEUE_LABEL) => {
                queue_seqs.insert(pr_num, ev.seq);
            }
            ("pull_request.unlabeled", QUEUE_LABEL) => {
                queue_seqs.remove(&pr_num);
            }
            ("pull_request.labeled", HOTFIX_LABEL) => {
                hotfix_requesters.insert(pr_num, ev.actor.clone());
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
        Some(a) if !a.is_empty() && allowed.contains(&a) => true,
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

/// Load a sealed journal snapshot iff its BLAKE3 digest is valid AND its state matches the
/// authoritative rebuild from `ModelGitHub`. Otherwise returns the rebuilt queue with reason.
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
