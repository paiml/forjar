//! FJ-SERVERLESS-001 M04: merge-queue batch commit builder and App-token fast-forward
//! operations against [`ModelGitHub`], enforcing C-14 (tested SHA == pushed SHA) and
//! C-18 (live PR head unchanged at merge time).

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
        pr_head_shas.insert(pr_num, pr.head_sha.clone());
    }
    let mut tip = base_sha.clone();
    for &pr_num in pr_numbers {
        let head = &pr_head_shas[&pr_num];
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

/// Enforce C-14 (`tested_sha == batch.batch_sha`), C-18 (every PR still open at tested head),
/// and green required checks, then fast-forward `base_ref` using the merge App `token` with
/// compare-and-swap on `batch.base_sha`. Returns the pushed SHA.
pub fn verify_and_fast_forward(
    gh: &mut ModelGitHub,
    token: &str,
    batch: &BatchCommit,
    tested_sha: &str,
    required_checks: &[&str],
) -> Result<String, BatchBuilderError> {
    if required_checks.is_empty() {
        return Err(BatchBuilderError::NoRequiredChecks);
    }
    if tested_sha != batch.batch_sha {
        return Err(BatchBuilderError::TestedShaMismatch {
            batch_sha: batch.batch_sha.clone(),
            tested_sha: tested_sha.to_owned(),
        });
    }
    for (&pr_num, expected_head) in &batch.pr_head_shas {
        let live = gh.get_pr(&batch.repo, pr_num)?;
        if live.state != PrState::Open {
            return Err(BatchBuilderError::PrNotOpen {
                pr: pr_num,
                state: live.state,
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
    for &check in required_checks {
        let conclusion = gh.get_check(&batch.repo, tested_sha, check);
        if conclusion != Some(CheckConclusion::Success) {
            return Err(BatchBuilderError::RequiredCheckNotGreen {
                sha: tested_sha.to_owned(),
                check: check.to_owned(),
                conclusion,
            });
        }
    }
    gh.fast_forward_ref(
        token,
        &batch.repo,
        &batch.base_ref,
        &batch.base_sha,
        tested_sha,
    )?;
    let pushed = gh.get_ref(&batch.repo, &batch.base_ref)?.to_owned();
    Ok(pushed)
}

#[cfg(test)]
mod tests {
    use super::{BatchBuilderError as E, *};

    fn setup() -> (ModelGitHub, Vec<u64>) {
        let mut gh = ModelGitHub::new("tok-merge-app").expect("gh");
        gh.init_repo("paiml/forjar", "main", "base0").expect("init");
        let c1 = gh
            .create_commit("paiml/forjar", "base0", "pr1")
            .expect("c1");
        let c2 = gh
            .create_commit("paiml/forjar", "base0", "pr2")
            .expect("c2");
        let p1 = gh
            .open_pr("paiml/forjar", "PR 1", &c1, "main", Some("PMAT-1579"))
            .expect("p1");
        let p2 = gh
            .open_pr("paiml/forjar", "PR 2", &c2, "main", Some("PMAT-1579"))
            .expect("p2");
        (gh, vec![p1, p2])
    }

    #[test]
    fn c14_tested_sha_equals_pushed_sha_on_model_github() {
        let (mut gh, prs) = setup();
        let batch = build_batch_commit(&mut gh, "paiml/forjar", "main", &prs).expect("batch");
        gh.set_check(
            "paiml/forjar",
            &batch.batch_sha,
            "ci/gate",
            CheckConclusion::Success,
        )
        .expect("chk1");
        gh.set_check(
            "paiml/forjar",
            &batch.batch_sha,
            "gate",
            CheckConclusion::Success,
        )
        .expect("chk2");
        let pushed = verify_and_fast_forward(
            &mut gh,
            "tok-merge-app",
            &batch,
            &batch.batch_sha,
            &["ci/gate", "gate"],
        )
        .expect("ff");
        assert_eq!(pushed, batch.batch_sha);
        assert_eq!(
            gh.get_ref("paiml/forjar", "main").expect("ref"),
            batch.batch_sha
        );
    }

    #[test]
    fn rejects_wrong_token_untested_sha_red_check_cas_race_and_invalid_batches() {
        let (mut gh, prs) = setup();
        assert_eq!(
            build_batch_commit(&mut gh, "paiml/forjar", "main", &[]),
            Err(E::EmptyBatch)
        );
        assert_eq!(
            build_batch_commit(&mut gh, "paiml/forjar", "main", &[1, 1]),
            Err(E::DuplicatePr(1))
        );
        let batch = build_batch_commit(&mut gh, "paiml/forjar", "main", &prs).expect("batch");
        assert_eq!(
            verify_and_fast_forward(&mut gh, "tok-merge-app", &batch, &batch.batch_sha, &[]),
            Err(E::NoRequiredChecks)
        );
        assert!(matches!(
            verify_and_fast_forward(&mut gh, "tok-merge-app", &batch, "other-sha", &["ci/gate"]),
            Err(E::TestedShaMismatch { .. })
        ));
        assert!(matches!(
            verify_and_fast_forward(
                &mut gh,
                "tok-merge-app",
                &batch,
                &batch.batch_sha,
                &["ci/gate"]
            ),
            Err(E::RequiredCheckNotGreen {
                conclusion: None,
                ..
            })
        ));
        gh.set_check(
            "paiml/forjar",
            &batch.batch_sha,
            "ci/gate",
            CheckConclusion::Success,
        )
        .expect("chk");
        // Wrong App token rejected
        assert!(matches!(
            verify_and_fast_forward(
                &mut gh,
                "wrong-token",
                &batch,
                &batch.batch_sha,
                &["ci/gate"]
            ),
            Err(E::GitHub(ModelGitHubError::Unauthorized(_)))
        ));
        // Out-of-band push to main triggers CAS mismatch
        let race = gh
            .create_commit("paiml/forjar", "base0", "race")
            .expect("race");
        gh.fast_forward_ref("tok-merge-app", "paiml/forjar", "main", "base0", &race)
            .expect("race-ff");
        assert!(matches!(
            verify_and_fast_forward(
                &mut gh,
                "tok-merge-app",
                &batch,
                &batch.batch_sha,
                &["ci/gate"]
            ),
            Err(E::GitHub(ModelGitHubError::CasMismatch { .. }))
        ));
        // Display coverage
        for err in [
            E::EmptyBatch,
            E::DuplicatePr(1),
            E::NoRequiredChecks,
            E::PrNotOpen {
                pr: 1,
                state: PrState::Closed,
            },
            E::BaseRefMismatch {
                pr: 1,
                expected: "main".into(),
                actual: "dev".into(),
            },
            E::HeadMoved {
                pr: 1,
                expected: "a".into(),
                actual: "b".into(),
            },
            E::RequiredCheckNotGreen {
                sha: "s".into(),
                check: "c".into(),
                conclusion: None,
            },
            E::TestedShaMismatch {
                batch_sha: "a".into(),
                tested_sha: "b".into(),
            },
            E::GitHub(ModelGitHubError::PrNotFound(1)),
        ] {
            assert!(!err.to_string().is_empty());
        }
    }
}
