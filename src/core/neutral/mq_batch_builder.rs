//! FJ-SERVERLESS-001 M04: merge-queue batch commit builder and App-token fast-forward
//! operations against [`ModelGitHub`], enforcing C-14 (tested SHA == pushed SHA) and
//! C-18 (live PR head, open state, and base_ref unchanged at merge time).
//!
//! The batch is a first-parent chain of two-parent merge commits on `base_sha`, one per PR in
//! FIFO order; each commit's second parent is that PR's head, so `batch_sha` contains exactly
//! those heads by its parents, not by its message. Pushing marks the PRs merged in the same
//! step, so a merged PR cannot be batched again. Model abstraction note: the model has no
//! trees, so a commit's content is its parents; the live git adapter must in addition
//! recompute each merge tree and refuse a commit whose tree differs (an "evil merge").

use crate::core::neutral::model_github::{CheckConclusion, ModelGitHub, ModelGitHubError, PrState};
use crate::core::neutral::model_github_ops::CasUpdate;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Immutable record of a batch merge commit built on top of `base_sha`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
    InvalidCheckName(String),
    DuplicateCheck(String),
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
            Self::InvalidCheckName(name) => {
                write!(f, "invalid required check name '{name}'")
            }
            Self::DuplicateCheck(name) => {
                write!(f, "duplicate required check '{name}'")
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

/// Canonical message of the batch merge commit for `pr` at `head`. Compared by exact string
/// equality, never parsed, so `#01` or `#+1` can never stand in for `#1`.
fn batch_message(pr: u64, head: &str, base_ref: &str) -> String {
    format!("mq-batch: merge #{pr} ({head}) into {base_ref}")
}

/// Build a deterministic chain of merge commits on `ModelGitHub` from `base_ref`'s current tip
/// across `pr_numbers` (in FIFO order), returning the resulting [`BatchCommit`]. Merge commits
/// are content addressed, so the same state and order always give the same `batch_sha`, and a
/// build that fails part way leaves only unreferenced objects that a retry recreates as-is.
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
        let msg = batch_message(pr_num, &head, base_ref);
        tip = gh.create_merge_commit(repo, &tip, &head, &msg)?;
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

/// Bind the record to `batch_sha` by commit parents. Walking first parents back from
/// `batch_sha` must pass exactly one merge commit per declared PR, newest first, and then land
/// on `base_sha`. Each merge commit's second parent must be that PR's declared head (so the
/// commit contains that history), and its message must equal [`batch_message`] for that PR
/// (binding the PR number). A dropped, extra, reordered or substituted PR, a commit that is not
/// a merge, or a chain built on another base is refused. The message alone proves nothing: a
/// commit naming a head it does not have as a parent is refused.
fn check_pr_set_bound_to_chain(
    gh: &ModelGitHub,
    batch: &BatchCommit,
) -> Result<(), BatchBuilderError> {
    let refuse = BatchBuilderError::InconsistentBatch;
    let mut cur = batch.batch_sha.as_str();
    for &pr in batch.pr_numbers.iter().rev() {
        let head = batch
            .pr_head_shas
            .get(&pr)
            .ok_or_else(|| refuse(format!("missing head_sha for PR #{pr}")))?;
        let commit = gh.get_commit(&batch.repo, cur)?;
        if commit.merge_parent.as_deref() != Some(head.as_str()) {
            return Err(refuse(format!(
                "commit {cur} does not merge PR #{pr} head {head}"
            )));
        }
        if commit.message != batch_message(pr, head, &batch.base_ref) {
            return Err(refuse(format!(
                "commit {cur} is not the batch merge of PR #{pr} into {}",
                batch.base_ref
            )));
        }
        cur = commit
            .parent
            .as_deref()
            .ok_or_else(|| refuse(format!("commit {cur} has no first parent")))?;
    }
    if cur != batch.base_sha {
        return Err(refuse(format!(
            "chain from {} reaches {cur} after the declared PRs, not base {}",
            batch.batch_sha, batch.base_sha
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
    let mut seen = BTreeSet::new();
    for &check in required_checks {
        if check.trim().is_empty() || check.trim() != check {
            return Err(BatchBuilderError::InvalidCheckName(check.to_owned()));
        }
        if !seen.insert(check) {
            return Err(BatchBuilderError::DuplicateCheck(check.to_owned()));
        }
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

/// Enforce that the record is bound to `batch_sha` by parents (see
/// [`check_pr_set_bound_to_chain`]), C-14 (`tested_sha == batch.batch_sha`, and that SHA is
/// what the CAS push writes), C-18 (every PR in the batch still open, targeting
/// `batch.base_ref`, at its batched head), and green required checks. Then fast-forward
/// `base_ref` with the merge App `token` and CAS on `batch.base_sha`, marking every batched PR
/// merged in the same model step. Every check runs before the ref moves. Returns the pushed SHA.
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
    let cas = CasUpdate {
        reference: &batch.base_ref,
        expected_parent: &batch.base_sha,
        new_sha: tested_sha,
    };
    gh.fast_forward_merging_prs(token, &batch.repo, &cas, &batch.pr_numbers)?;
    Ok(tested_sha.to_owned())
}

#[cfg(test)]
#[path = "mq_batch_builder_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "mq_batch_builder_chain_tests.rs"]
mod chain_tests;
