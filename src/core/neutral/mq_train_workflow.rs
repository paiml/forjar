//! FJ-SERVERLESS-001 M05: merge-train workflow in provider-neutral form (`form` -> `test` ->
//! `green` fast-forward) executed against [`ModelGitHub`] with two-parent merge commits,
//! atomic [`ModelGitHub::fast_forward_merging_prs`], C-14 postcondition enforcement, and
//! deterministic local replay history verification.
//!
//! Any non-`Success` check conclusion (`Failure` or `Pending`) is conservatively treated as
//! red (`BisectRequired`) so no untested or partial batch can fast-forward.

use crate::core::neutral::model_github::{CheckConclusion, ModelGitHub, ModelGitHubError, PrState};
use crate::core::neutral::model_github_ops::CasUpdate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// Stages of the provider-neutral merge-train workflow (§10.2 M05).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrainStep {
    Form,
    Test,
    GreenFastForward,
    BisectRequired,
}

/// Parameters for one [`run_train_cycle`] invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrainSpec<'a> {
    pub token: &'a str,
    pub repo: &'a str,
    pub base_ref: &'a str,
    pub batch_prs: &'a [u64],
    pub required_checks: &'a [&'a str],
}

/// Deterministic trace entry recorded for local workflow replay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainTraceEntry {
    pub step: TrainStep,
    pub sha: String,
    pub detail: String,
}

/// Result of running one train cycle (`form` -> `test` -> `green` or `bisect`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainRunResult {
    pub repo: String,
    pub base_ref: String,
    pub batch_prs: Vec<u64>,
    pub tested_sha: String,
    pub merged_sha: Option<String>,
    pub trace: Vec<TrainTraceEntry>,
}

/// Typed errors for M05 train workflow execution and local replay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrainError {
    EmptyBatch,
    DuplicatePr(u64),
    NoRequiredChecks,
    BlankCheckName,
    DuplicateCheck(String),
    PrNotOpen(u64),
    BaseRefMismatch {
        pr: u64,
        expected: String,
        actual: String,
    },
    C14Violation {
        tested: String,
        landed: String,
    },
    ReplayDivergence {
        step_index: usize,
        expected: String,
        actual: String,
    },
    GitHub(ModelGitHubError),
}

impl From<ModelGitHubError> for TrainError {
    fn from(err: ModelGitHubError) -> Self {
        Self::GitHub(err)
    }
}

impl fmt::Display for TrainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyBatch => write!(f, "train workflow requires at least one PR"),
            Self::DuplicatePr(pr) => write!(f, "duplicate PR #{pr} in train batch"),
            Self::NoRequiredChecks => write!(f, "train workflow requires at least one check"),
            Self::BlankCheckName => write!(f, "required check name must be non-blank"),
            Self::DuplicateCheck(c) => write!(f, "duplicate required check '{c}' in train spec"),
            Self::PrNotOpen(pr) => write!(f, "PR #{pr} is not open"),
            Self::BaseRefMismatch {
                pr,
                expected,
                actual,
            } => write!(f, "PR #{pr} targets '{actual}', expected '{expected}'"),
            Self::C14Violation { tested, landed } => {
                write!(
                    f,
                    "C-14 violation: landed SHA '{landed}' != tested '{tested}'"
                )
            }
            Self::ReplayDivergence {
                step_index,
                expected,
                actual,
            } => write!(
                f,
                "replay diverged at step {step_index}: expected {expected}, got {actual}"
            ),
            Self::GitHub(e) => write!(f, "github model error: {e}"),
        }
    }
}

impl std::error::Error for TrainError {}

/// Enforce C-14 postcondition: both SHAs must be non-blank and `landed` must equal `tested`.
pub fn check_c14(tested: &str, landed: &str) -> Result<(), TrainError> {
    if tested.trim().is_empty() || landed.trim().is_empty() || landed != tested {
        return Err(TrainError::C14Violation {
            tested: tested.to_owned(),
            landed: landed.to_owned(),
        });
    }
    Ok(())
}

/// Run one deterministic merge-train cycle (`form` -> `test` -> `green` or `bisect`).
///
/// `run_checks` is called once with `(tested_sha, check_name)` per required check to model
/// CI execution. Only when every required check concludes `Success` does the workflow
/// atomically fast-forward `base_ref` to the exact `tested_sha` and mark every PR in the
/// batch `Merged` (enforcing the C-14 postcondition).
pub fn run_train_cycle<F>(
    gh: &mut ModelGitHub,
    spec: &TrainSpec<'_>,
    mut run_checks: F,
) -> Result<TrainRunResult, TrainError>
where
    F: FnMut(&str, &str) -> CheckConclusion,
{
    validate_train_inputs(gh, spec)?;
    let base_sha = gh.get_ref(spec.repo, spec.base_ref)?.to_owned();
    let tip = form_batch_chain(gh, spec, &base_sha)?;
    let mut trace = vec![TrainTraceEntry {
        step: TrainStep::Form,
        sha: tip.clone(),
        detail: format!("formed batch {:?} on {base_sha}", spec.batch_prs),
    }];

    let all_green = run_required_checks(gh, spec, &tip, &mut trace, &mut run_checks)?;
    let merged_sha = if all_green {
        let cas = CasUpdate {
            reference: spec.base_ref,
            expected_parent: &base_sha,
            new_sha: &tip,
        };
        gh.fast_forward_merging_prs(spec.token, spec.repo, &cas, spec.batch_prs)?;
        let landed = gh.get_ref(spec.repo, spec.base_ref)?.to_owned();
        check_c14(&tip, &landed)?;
        trace.push(TrainTraceEntry {
            step: TrainStep::GreenFastForward,
            sha: landed.clone(),
            detail: format!("fast-forwarded {} -> {landed}", spec.base_ref),
        });
        Some(landed)
    } else {
        trace.push(TrainTraceEntry {
            step: TrainStep::BisectRequired,
            sha: tip.clone(),
            detail: "batch red; handing off to M06 bisector".into(),
        });
        None
    };

    Ok(TrainRunResult {
        repo: spec.repo.to_owned(),
        base_ref: spec.base_ref.to_owned(),
        batch_prs: spec.batch_prs.to_vec(),
        tested_sha: tip,
        merged_sha,
        trace,
    })
}

fn form_batch_chain(
    gh: &mut ModelGitHub,
    spec: &TrainSpec<'_>,
    base_sha: &str,
) -> Result<String, TrainError> {
    let mut tip = base_sha.to_owned();
    for &pr_num in spec.batch_prs {
        let head = gh.get_pr(spec.repo, pr_num)?.head_sha.clone();
        tip =
            gh.create_merge_commit(spec.repo, &tip, &head, &format!("train: #{pr_num}@{head}"))?;
    }
    Ok(tip)
}

fn run_required_checks<F>(
    gh: &mut ModelGitHub,
    spec: &TrainSpec<'_>,
    tip: &str,
    trace: &mut Vec<TrainTraceEntry>,
    run_checks: &mut F,
) -> Result<bool, TrainError>
where
    F: FnMut(&str, &str) -> CheckConclusion,
{
    let mut all_green = true;
    for &chk in spec.required_checks {
        let conclusion = run_checks(tip, chk);
        gh.set_check(spec.repo, tip, chk, conclusion)?;
        trace.push(TrainTraceEntry {
            step: TrainStep::Test,
            sha: tip.to_owned(),
            detail: format!("{chk}={conclusion:?}"),
        });
        if conclusion != CheckConclusion::Success {
            all_green = false;
        }
    }
    Ok(all_green)
}

fn validate_unique_checks(checks: &[&str]) -> Result<(), TrainError> {
    if checks.is_empty() {
        return Err(TrainError::NoRequiredChecks);
    }
    let mut seen = BTreeSet::new();
    for &chk in checks {
        if chk.trim().is_empty() {
            return Err(TrainError::BlankCheckName);
        }
        if !seen.insert(chk) {
            return Err(TrainError::DuplicateCheck(chk.to_owned()));
        }
    }
    Ok(())
}

fn validate_train_inputs(gh: &ModelGitHub, spec: &TrainSpec<'_>) -> Result<(), TrainError> {
    if spec.batch_prs.is_empty() {
        return Err(TrainError::EmptyBatch);
    }
    validate_unique_checks(spec.required_checks)?;
    let mut seen_prs = BTreeSet::new();
    for &pr_num in spec.batch_prs {
        if !seen_prs.insert(pr_num) {
            return Err(TrainError::DuplicatePr(pr_num));
        }
        let pr = gh.get_pr(spec.repo, pr_num)?;
        if pr.state != PrState::Open {
            return Err(TrainError::PrNotOpen(pr_num));
        }
        if pr.base_ref != spec.base_ref {
            return Err(TrainError::BaseRefMismatch {
                pr: pr_num,
                expected: spec.base_ref.to_owned(),
                actual: pr.base_ref.clone(),
            });
        }
    }
    Ok(())
}

/// Verify that a replayed trace matches a recorded trace step-for-step (W18/M05 local replay).
pub fn verify_replay(
    recorded: &[TrainTraceEntry],
    replayed: &[TrainTraceEntry],
) -> Result<(), TrainError> {
    let len = recorded.len().max(replayed.len());
    for i in 0..len {
        let exp = recorded.get(i);
        let act = replayed.get(i);
        if exp != act {
            return Err(TrainError::ReplayDivergence {
                step_index: i,
                expected: format!("{exp:?}"),
                actual: format!("{act:?}"),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "mq_train_workflow_tests.rs"]
mod tests;
