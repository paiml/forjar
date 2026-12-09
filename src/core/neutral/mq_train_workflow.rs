//! FJ-SERVERLESS-001 M05: merge-train workflow in provider-neutral form (`form` -> `test` ->
//! `green` fast-forward, `checks_pending`, or `bisect_required`) executed against
//! [`ModelGitHub`] with up-front App-token validation, two-parent merge commits, pre-merge
//! C-18 head verification, C-14 postcondition check, and deterministic trace comparison.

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
    ChecksPending,
    BisectRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckAggregate {
    AllGreen,
    Pending,
    Failed,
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

/// Deterministic trace entry recorded for workflow replay comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainTraceEntry {
    pub step: TrainStep,
    pub sha: String,
    pub detail: String,
}

/// Result of running one train cycle (`form` -> `test` -> `green`, `checks_pending`, or `bisect`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainRunResult {
    pub repo: String,
    pub base_ref: String,
    pub batch_prs: Vec<u64>,
    pub tested_sha: String,
    pub merged_sha: Option<String>,
    pub trace: Vec<TrainTraceEntry>,
}

/// Typed errors for M05 train workflow execution and trace comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrainError {
    EmptyBatch,
    DuplicatePr(u64),
    NoRequiredChecks,
    InvalidCheckName(String),
    DuplicateCheck(String),
    PrNotOpen(u64),
    BaseRefMismatch {
        pr: u64,
        expected: String,
        actual: String,
    },
    PrHeadMoved {
        pr: u64,
        tested_head: String,
        live_head: String,
    },
    C14Violation {
        tested: String,
        landed: String,
    },
    EmptyTrace,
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
            Self::InvalidCheckName(c) => {
                write!(f, "required check name '{c}' must be non-blank and trimmed")
            }
            Self::DuplicateCheck(c) => write!(f, "duplicate required check '{c}' in train spec"),
            Self::PrNotOpen(pr) => write!(f, "PR #{pr} is not open"),
            Self::BaseRefMismatch {
                pr,
                expected,
                actual,
            } => write!(f, "PR #{pr} targets '{actual}', expected '{expected}'"),
            Self::PrHeadMoved {
                pr,
                tested_head,
                live_head,
            } => write!(
                f,
                "PR #{pr} head moved during test: tested '{tested_head}' != live '{live_head}' (C-18)"
            ),
            Self::C14Violation { tested, landed } => {
                write!(
                    f,
                    "C-14 violation: landed SHA '{landed}' != tested '{tested}'"
                )
            }
            Self::EmptyTrace => write!(f, "recorded replay trace must not be empty"),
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

/// Enforce C-14 postcondition: `tested` must be non-blank and `landed` must equal `tested`.
pub fn check_c14(tested: &str, landed: &str) -> Result<(), TrainError> {
    if tested.trim().is_empty() || landed != tested {
        return Err(TrainError::C14Violation {
            tested: tested.to_owned(),
            landed: landed.to_owned(),
        });
    }
    Ok(())
}

/// Pre-merge C-18 check verifying that every PR in `formed_heads` is still `Open`, targets
/// `spec.base_ref`, and has not moved away from the `head_sha` merged into the tested commit.
///
/// Note: this is a read-then-merge pre-check (single-threaded against `ModelGitHub`, not a
/// server-side atomic PR-head CAS).
pub fn verify_pre_merge_state(
    gh: &ModelGitHub,
    spec: &TrainSpec<'_>,
    formed_heads: &[(u64, String)],
) -> Result<(), TrainError> {
    for (pr_num, tested_head) in formed_heads {
        let pr = gh.get_pr(spec.repo, *pr_num)?;
        if pr.state != PrState::Open {
            return Err(TrainError::PrNotOpen(*pr_num));
        }
        if pr.base_ref != spec.base_ref {
            return Err(TrainError::BaseRefMismatch {
                pr: *pr_num,
                expected: spec.base_ref.to_owned(),
                actual: pr.base_ref.clone(),
            });
        }
        if pr.head_sha != *tested_head {
            return Err(TrainError::PrHeadMoved {
                pr: *pr_num,
                tested_head: tested_head.clone(),
                live_head: pr.head_sha.clone(),
            });
        }
    }
    Ok(())
}

/// Run one deterministic merge-train cycle (`form` -> `test` -> `green`, `checks_pending`, or
/// `bisect_required`).
///
/// Validates the App token up front before creating commits or invoking `run_checks`.
/// `run_checks` receives `(&mut ModelGitHub, tested_sha, check_name)` per required check.
/// Any `Failure` takes precedence over `Pending` (`BisectRequired`); `Pending` without
/// `Failure` returns `ChecksPending` with `merged_sha = None` (caller must re-run once
/// checks settle). Only when every required check concludes `Success` does the workflow run
/// `verify_pre_merge_state`, delegate CAS fast-forward + PR merge to
/// `ModelGitHub::fast_forward_merging_prs`, and assert `check_c14`.
///
/// Post-landing alarm note: if `check_c14` ever returns `Err(TrainError::C14Violation { tested, landed })`,
/// `base_ref` has already moved to `landed` without rollback; callers must inspect `base_ref`
/// rather than assuming no ref update occurred.
pub fn run_train_cycle<F>(
    gh: &mut ModelGitHub,
    spec: &TrainSpec<'_>,
    run_checks: F,
) -> Result<TrainRunResult, TrainError>
where
    F: FnMut(&mut ModelGitHub, &str, &str) -> CheckConclusion,
{
    execute_train_cycle(gh, spec, run_checks, land_via_model_github)
}

fn land_via_model_github(
    gh: &mut ModelGitHub,
    spec: &TrainSpec<'_>,
    base_sha: &str,
    tip: &str,
) -> Result<String, TrainError> {
    let cas = CasUpdate {
        reference: spec.base_ref,
        expected_parent: base_sha,
        new_sha: tip,
    };
    gh.fast_forward_merging_prs(spec.token, spec.repo, &cas, spec.batch_prs)?;
    Ok(gh.get_ref(spec.repo, spec.base_ref)?.to_owned())
}

fn execute_train_cycle<F, L>(
    gh: &mut ModelGitHub,
    spec: &TrainSpec<'_>,
    mut run_checks: F,
    mut land: L,
) -> Result<TrainRunResult, TrainError>
where
    F: FnMut(&mut ModelGitHub, &str, &str) -> CheckConclusion,
    L: FnMut(&mut ModelGitHub, &TrainSpec<'_>, &str, &str) -> Result<String, TrainError>,
{
    gh.require_token(spec.token)?;
    validate_train_inputs(gh, spec)?;
    let base_sha = gh.get_ref(spec.repo, spec.base_ref)?.to_owned();
    let (tip, formed_heads) = form_batch_chain(gh, spec, &base_sha)?;
    let mut trace = vec![TrainTraceEntry {
        step: TrainStep::Form,
        sha: tip.clone(),
        detail: format!("formed batch {:?} on {base_sha}", spec.batch_prs),
    }];

    let aggregate = run_required_checks(gh, spec, &tip, &mut trace, &mut run_checks)?;
    let merged_sha = match aggregate {
        CheckAggregate::AllGreen => {
            verify_pre_merge_state(gh, spec, &formed_heads)?;
            let landed = land(gh, spec, &base_sha, &tip)?;
            check_c14(&tip, &landed)?;
            trace.push(TrainTraceEntry {
                step: TrainStep::GreenFastForward,
                sha: landed.clone(),
                detail: format!("fast-forwarded {} -> {landed}", spec.base_ref),
            });
            Some(landed)
        }
        CheckAggregate::Pending => {
            trace.push(TrainTraceEntry {
                step: TrainStep::ChecksPending,
                sha: tip.clone(),
                detail: "required checks still pending; caller must re-run after checks settle"
                    .into(),
            });
            None
        }
        CheckAggregate::Failed => {
            trace.push(TrainTraceEntry {
                step: TrainStep::BisectRequired,
                sha: tip.clone(),
                detail: "batch red; handing off to M06 bisector".into(),
            });
            None
        }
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
) -> Result<(String, Vec<(u64, String)>), TrainError> {
    let mut tip = base_sha.to_owned();
    let mut formed_heads = Vec::with_capacity(spec.batch_prs.len());
    for &pr_num in spec.batch_prs {
        let head = gh.get_pr(spec.repo, pr_num)?.head_sha.clone();
        tip =
            gh.create_merge_commit(spec.repo, &tip, &head, &format!("train: #{pr_num}@{head}"))?;
        formed_heads.push((pr_num, head));
    }
    Ok((tip, formed_heads))
}

fn conclusion_wire(c: CheckConclusion) -> &'static str {
    match c {
        CheckConclusion::Pending => "pending",
        CheckConclusion::Success => "success",
        CheckConclusion::Failure => "failure",
    }
}

fn run_required_checks<F>(
    gh: &mut ModelGitHub,
    spec: &TrainSpec<'_>,
    tip: &str,
    trace: &mut Vec<TrainTraceEntry>,
    run_checks: &mut F,
) -> Result<CheckAggregate, TrainError>
where
    F: FnMut(&mut ModelGitHub, &str, &str) -> CheckConclusion,
{
    let mut any_failed = false;
    let mut any_pending = false;
    for &chk in spec.required_checks {
        let conclusion = run_checks(gh, tip, chk);
        gh.set_check(spec.repo, tip, chk, conclusion)?;
        trace.push(TrainTraceEntry {
            step: TrainStep::Test,
            sha: tip.to_owned(),
            detail: format!("{chk}={}", conclusion_wire(conclusion)),
        });
        match conclusion {
            CheckConclusion::Failure => any_failed = true,
            CheckConclusion::Pending => any_pending = true,
            CheckConclusion::Success => {}
        }
    }
    if any_failed {
        Ok(CheckAggregate::Failed)
    } else if any_pending {
        Ok(CheckAggregate::Pending)
    } else {
        Ok(CheckAggregate::AllGreen)
    }
}

fn validate_unique_checks(checks: &[&str]) -> Result<(), TrainError> {
    if checks.is_empty() {
        return Err(TrainError::NoRequiredChecks);
    }
    let mut seen = BTreeSet::new();
    for &chk in checks {
        if chk.trim().is_empty() || chk.trim() != chk {
            return Err(TrainError::InvalidCheckName(chk.to_owned()));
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

/// Verify that a non-empty recorded trace matches a replayed trace step-for-step (W18/M05).
pub fn verify_replay(
    recorded: &[TrainTraceEntry],
    replayed: &[TrainTraceEntry],
) -> Result<(), TrainError> {
    if recorded.is_empty() {
        return Err(TrainError::EmptyTrace);
    }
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
