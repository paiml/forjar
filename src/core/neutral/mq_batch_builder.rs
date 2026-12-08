//! FJ-SERVERLESS-001 M04: merge-queue batch commit builder and App-token fast-forward
//! operations against [`ModelGitHub`], enforcing C-14 (tested SHA == pushed SHA) and
//! C-18 (live PR head, open state, and base_ref unchanged at merge time).
//!
//! Model abstraction note: [`ModelGitHub::create_commit`] records a single-parent commit
//! chain referencing each PR's head SHA in the commit message rather than full multi-parent
//! Git tree merges; real Git merge-tree construction lives in the live git adapter.

use crate::core::neutral::model_github::{CheckConclusion, ModelGitHub, ModelGitHubError, PrState};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Immutable record of a batch merge commit built on top of `base_sha`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchCommit {
    pub repo: String,
    pub base_ref: String,
    pub base_sha: String,
    pub pr_numbers: Vec<u64>,
    pub pr_head_shas: BTreeMap<u64, String>,
    pub batch_sha: String,
}

/// Typed errors for M04 batch build and App-token fast-forward operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BatchBuilderError {
    EmptyBatch,
    DuplicatePr(u64),
    InconsistentBatch(String),
    NoRequiredChecks,
    PrNotOpen {
        pr: u64,
        state: PrState,
    },
    BaseRefMismatch {
        pr: u64,
        expected: String,
        actual: String,
    },
    HeadMoved {
        pr: u64,
        expected: String,
        actual: String,
    },
    RequiredCheckNotGreen {
        sha: String,
        check: String,
        conclusion: Option<CheckConclusion>,
    },
    TestedShaMismatch {
        batch_sha: String,
        tested_sha: String,
    },
    GitHub(ModelGitHubError),
}

impl From<ModelGitHubError> for BatchBuilderError {
    fn from(err: ModelGitHubError) -> Self {
        Self::GitHub(err)
    }
}

impl fmt::Display for BatchBuilderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyBatch => write!(f, "cannot build merge-queue batch with zero PRs"),
            Self::DuplicatePr(pr) => write!(f, "duplicate PR #{pr} in merge-queue batch"),
            Self::InconsistentBatch(msg) => write!(f, "inconsistent batch record: {msg}"),
            Self::NoRequiredChecks => {
                write!(f, "fast-forward requires at least one required check")
            }
            Self::PrNotOpen { pr, state } => write!(f, "PR #{pr} is {state:?}, expected Open"),
            Self::BaseRefMismatch {
                pr,
                expected,
                actual,
            } => write!(f, "PR #{pr} base_ref '{actual}' != '{expected}'"),
            Self::HeadMoved {
                pr,
                expected,
                actual,
            } => write!(
                f,
                "PR #{pr} head moved (C-18): expected {expected}, live {actual}"
            ),
            Self::RequiredCheckNotGreen {
                sha,
                check,
                conclusion,
            } => write!(
                f,
                "commit {sha} check '{check}' is {conclusion:?}, expected Success"
            ),
            Self::TestedShaMismatch {
                batch_sha,
                tested_sha,
            } => write!(
                f,
                "C-14 violation: tested SHA {tested_sha} != batch SHA {batch_sha}"
            ),
            Self::GitHub(err) => write!(f, "github model error: {err}"),
        }
    }
}

impl std::error::Error for BatchBuilderError {}

/// Build a deterministic chain of merge commits on `ModelGitHub` from `base_ref`'s current tip
/// across `pr_numbers` (in FIFO order), returning the resulting [`BatchCommit`].
pub fn build_batch_commit(
    gh: &mut ModelGitHub,
    repo: &str,
    base_ref: &str,
    pr_numbers: &[u64],
) -> Result<BatchCommit, BatchBuilderError> {
    if pr_numbers.is_empty() {
        return Err(BatchBuilderError::EmptyBatch);
    }
    let mut seen = BTreeSet::new();
    for &pr in pr_numbers {
        if !seen.insert(pr) {
            return Err(BatchBuilderError::DuplicatePr(pr));
        }
    }
    let base_sha = gh.get_ref(repo, base_ref)?.to_owned();
    let mut ordered_heads = Vec::with_capacity(pr_numbers.len());
    let mut pr_head_shas = BTreeMap::new();
    for &pr_num in pr_numbers {
        let pr = gh.get_pr(repo, pr_num)?;
        if pr.state != PrState::Open {
            return Err(BatchBuilderError::PrNotOpen {
                pr: pr_num,
                state: pr.state,
            });
        }
        if pr.base_ref != base_ref {
            return Err(BatchBuilderError::BaseRefMismatch {
                pr: pr_num,
                expected: base_ref.to_owned(),
                actual: pr.base_ref.clone(),
            });
        }
        ordered_heads.push((pr_num, pr.head_sha.clone()));
        pr_head_shas.insert(pr_num, pr.head_sha.clone());
    }
    let mut tip = base_sha.clone();
    for (pr_num, head) in ordered_heads {
        let msg = format!("mq-batch: merge #{pr_num} ({head}) into {base_ref}");
        tip = gh.create_commit(repo, &tip, &msg)?;
    }
    Ok(BatchCommit {
        repo: repo.to_owned(),
        base_ref: base_ref.to_owned(),
        base_sha,
        pr_numbers: pr_numbers.to_vec(),
        pr_head_shas,
        batch_sha: tip,
    })
}

fn validate_batch_consistency(batch: &BatchCommit) -> Result<(), BatchBuilderError> {
    if batch.pr_numbers.is_empty() {
        return Err(BatchBuilderError::EmptyBatch);
    }
    let mut seen = BTreeSet::new();
    for &pr in &batch.pr_numbers {
        if !seen.insert(pr) {
            return Err(BatchBuilderError::DuplicatePr(pr));
        }
    }
    let map_keys: BTreeSet<u64> = batch.pr_head_shas.keys().copied().collect();
    if seen != map_keys {
        return Err(BatchBuilderError::InconsistentBatch(
            "pr_numbers and pr_head_shas keys disagree".into(),
        ));
    }
    Ok(())
}

/// Parse one batch-chain commit message as written by [`build_batch_commit`]:
/// `mq-batch: merge #{pr} ({head}) into {base_ref}`. Returns `(pr, head)`.
fn parse_batch_message(msg: &str, base_ref: &str) -> Option<(u64, String)> {
    let rest = msg.strip_prefix("mq-batch: merge #")?;
    let (num, rest) = rest.split_once(" (")?;
    let (head, into) = rest.split_once(") into ")?;
    if into != base_ref {
        return None;
    }
    Some((num.parse().ok()?, head.to_owned()))
}

/// Bind the declared PR set to the chain (finding: a rehydrated record could drop or alter
/// PRs while `batch_sha` still carries them). Walk parents from `batch_sha` down to
/// `base_sha` and re-derive `(pr, head)` pairs oldest-first; they must equal
/// `pr_numbers` / `pr_head_shas` exactly, in order. The walk is bounded by the declared
/// count, so an extra PR in the chain, a missing link, or a non-batch commit is rejected.
fn check_pr_set_bound_to_chain(
    gh: &ModelGitHub,
    batch: &BatchCommit,
) -> Result<(), BatchBuilderError> {
    let max = batch.pr_numbers.len();
    let mut derived = Vec::with_capacity(max);
    let mut cur = batch.batch_sha.as_str();
    while cur != batch.base_sha {
        if derived.len() == max {
            return Err(BatchBuilderError::InconsistentBatch(format!(
                "chain from {} carries more PRs than the {max} declared",
                batch.batch_sha
            )));
        }
        let commit = gh.get_commit(&batch.repo, cur)?;
        let pr = parse_batch_message(&commit.message, &batch.base_ref).ok_or_else(|| {
            BatchBuilderError::InconsistentBatch(format!("commit {cur} is not a batch merge"))
        })?;
        derived.push(pr);
        cur = commit.parent.as_deref().ok_or_else(|| {
            BatchBuilderError::InconsistentBatch(format!(
                "chain from {} does not reach base {}",
                batch.batch_sha, batch.base_sha
            ))
        })?;
    }
    derived.reverse();
    let mut declared = Vec::with_capacity(max);
    for &pr in &batch.pr_numbers {
        let head = batch.pr_head_shas.get(&pr).ok_or_else(|| {
            BatchBuilderError::InconsistentBatch(format!("missing head_sha for PR #{pr}"))
        })?;
        declared.push((pr, head.clone()));
    }
    if derived != declared {
        return Err(BatchBuilderError::InconsistentBatch(format!(
            "PR set re-derived from batch {} is {derived:?}, record declares {declared:?}",
            batch.batch_sha
        )));
    }
    Ok(())
}

fn check_live_prs(gh: &ModelGitHub, batch: &BatchCommit) -> Result<(), BatchBuilderError> {
    for &pr_num in &batch.pr_numbers {
        let expected_head = batch.pr_head_shas.get(&pr_num).ok_or_else(|| {
            BatchBuilderError::InconsistentBatch(format!("missing head_sha for PR #{pr_num}"))
        })?;
        let live = gh.get_pr(&batch.repo, pr_num)?;
        if live.state != PrState::Open {
            return Err(BatchBuilderError::PrNotOpen {
                pr: pr_num,
                state: live.state,
            });
        }
        if live.base_ref != batch.base_ref {
            return Err(BatchBuilderError::BaseRefMismatch {
                pr: pr_num,
                expected: batch.base_ref.clone(),
                actual: live.base_ref.clone(),
            });
        }
        if &live.head_sha != expected_head {
            return Err(BatchBuilderError::HeadMoved {
                pr: pr_num,
                expected: expected_head.clone(),
                actual: live.head_sha.clone(),
            });
        }
    }
    Ok(())
}

fn check_required_green(
    gh: &ModelGitHub,
    repo: &str,
    tested_sha: &str,
    required_checks: &[&str],
) -> Result<(), BatchBuilderError> {
    if required_checks.is_empty() {
        return Err(BatchBuilderError::NoRequiredChecks);
    }
    for &check in required_checks {
        let conclusion = gh.get_check(repo, tested_sha, check);
        if conclusion != Some(CheckConclusion::Success) {
            return Err(BatchBuilderError::RequiredCheckNotGreen {
                sha: tested_sha.to_owned(),
                check: check.to_owned(),
                conclusion,
            });
        }
    }
    Ok(())
}

/// Enforce the PR set is re-derived from the chain (`batch_sha` back to `base_sha` must list
/// exactly `pr_numbers` / `pr_head_shas`, in order), C-14 (`tested_sha == batch.batch_sha ==
/// pushed_sha`), C-18 (every PR in the batch still open, targeting `batch.base_ref`, at its
/// batched head), and green required checks, then fast-forward `base_ref` using the merge App
/// `token` with CAS on `batch.base_sha`. Returns the pushed SHA.
pub fn verify_and_fast_forward(
    gh: &mut ModelGitHub,
    token: &str,
    batch: &BatchCommit,
    tested_sha: &str,
    required_checks: &[&str],
) -> Result<String, BatchBuilderError> {
    validate_batch_consistency(batch)?;
    check_pr_set_bound_to_chain(gh, batch)?;
    if tested_sha != batch.batch_sha {
        return Err(BatchBuilderError::TestedShaMismatch {
            batch_sha: batch.batch_sha.clone(),
            tested_sha: tested_sha.to_owned(),
        });
    }
    check_live_prs(gh, batch)?;
    check_required_green(gh, &batch.repo, tested_sha, required_checks)?;
    gh.fast_forward_ref(
        token,
        &batch.repo,
        &batch.base_ref,
        &batch.base_sha,
        tested_sha,
    )?;
    let pushed = gh.get_ref(&batch.repo, &batch.base_ref)?.to_owned();
    if pushed != tested_sha {
        return Err(BatchBuilderError::TestedShaMismatch {
            batch_sha: pushed,
            tested_sha: tested_sha.to_owned(),
        });
    }
    Ok(pushed)
}

#[cfg(test)]
#[path = "mq_batch_builder_tests.rs"]
mod tests;
