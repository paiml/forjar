//! FJ-SERVERLESS-001 M06 (contract C-16): red-batch bisector (`ParallelPrefix` and `Binary`),
//! culprit ejection, and order-preserving re-queue of all non-ejected PRs.
//!
//! Preconditions:
//! - Under a monotonic oracle (if prefix `batch[..k]` is red, every longer prefix is red),
//!   both `ParallelPrefix` and `Binary` isolate the earliest failing PR.
//! - On a non-monotonic oracle (e.g. a later PR masks an earlier failure, or flaky CI),
//!   `ParallelPrefix` picks the shortest red prefix while `Binary` may land on a different
//!   failing boundary.
//! - If no prefix fails and confirming the full batch returns `Green` (transient flake),
//!   `culprit` is `None` and the entire batch is returned in `requeue` in original order.
//! - If any evaluation returns `Inconclusive` (timeout / infra error), bisection aborts
//!   with [`BisectError::Inconclusive`] without ejecting any PR.
//! - When multiple culprits exist, one culprit is ejected per call and all non-ejected PRs
//!   (including later culprits) are returned in `requeue` for the caller to re-batch.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// Bisection strategy for isolating the culprit PR in a red batch (§8.2 / M06).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BisectStrategy {
    /// Evaluate prefixes `batch[..1] .. batch[..b]` in parallel and pick the shortest red prefix.
    ParallelPrefix,
    /// Binary search over closed interval `[lo, hi]` (at most `ceil(log2(b))` probes + optional
    /// full-batch confirmation when every shorter probe is green).
    Binary,
}

/// Three-state verdict returned by a prefix test oracle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrefixVerdict {
    Green,
    Red,
    Inconclusive,
}

/// Outcome of bisecting a batch: optional ejected culprit plus all non-ejected PRs in FIFO order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BisectOutcome {
    pub strategy: BisectStrategy,
    pub culprit: Option<u64>,
    pub requeue: Vec<u64>,
    pub tests_run: usize,
}

/// Typed errors for [`bisect_red_batch`], [`plan_parallel_prefixes`], and
/// [`resolve_parallel_verdicts`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BisectError {
    EmptyBatch,
    DuplicatePr(u64),
    Inconclusive { prefix_len: usize },
    VerdictCountMismatch { expected: usize, got: usize },
}

impl fmt::Display for BisectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyBatch => write!(f, "cannot bisect empty merge-queue batch"),
            Self::DuplicatePr(pr) => {
                write!(f, "cannot bisect batch containing duplicate PR #{pr}")
            }
            Self::Inconclusive { prefix_len } => {
                write!(
                    f,
                    "bisect aborted: prefix len {prefix_len} verdict was inconclusive"
                )
            }
            Self::VerdictCountMismatch { expected, got } => {
                write!(
                    f,
                    "parallel prefix verdict count mismatch: expected {expected}, got {got}"
                )
            }
        }
    }
}

impl std::error::Error for BisectError {}

fn validate_batch(batch: &[u64]) -> Result<(), BisectError> {
    if batch.is_empty() {
        return Err(BisectError::EmptyBatch);
    }
    let mut seen = BTreeSet::new();
    for &pr in batch {
        if !seen.insert(pr) {
            return Err(BisectError::DuplicatePr(pr));
        }
    }
    Ok(())
}

/// Plan all prefix slices `batch[..1], batch[..2], ..., batch[..b]` for parallel execution.
///
/// Fails closed with [`BisectError::EmptyBatch`] on an empty batch and
/// [`BisectError::DuplicatePr`] if any PR number appears more than once.
pub fn plan_parallel_prefixes(batch: &[u64]) -> Result<Vec<&[u64]>, BisectError> {
    validate_batch(batch)?;
    Ok((1..=batch.len()).map(|len| &batch[..len]).collect())
}

/// Resolve verdicts returned for [`plan_parallel_prefixes`] into a [`BisectOutcome`].
///
/// Fails closed with [`BisectError::EmptyBatch`] or [`BisectError::DuplicatePr`] before
/// inspecting `verdicts`.
pub fn resolve_parallel_verdicts(
    batch: &[u64],
    verdicts: &[PrefixVerdict],
) -> Result<BisectOutcome, BisectError> {
    validate_batch(batch)?;
    if verdicts.len() != batch.len() {
        return Err(BisectError::VerdictCountMismatch {
            expected: batch.len(),
            got: verdicts.len(),
        });
    }
    let mut first_red: Option<usize> = None;
    for (idx, verdict) in verdicts.iter().enumerate() {
        match verdict {
            PrefixVerdict::Inconclusive => {
                return Err(BisectError::Inconclusive {
                    prefix_len: idx + 1,
                });
            }
            PrefixVerdict::Red if first_red.is_none() => first_red = Some(idx),
            PrefixVerdict::Green | PrefixVerdict::Red => {}
        }
    }
    Ok(build_outcome(
        BisectStrategy::ParallelPrefix,
        batch,
        first_red,
        verdicts.len(),
    ))
}

fn build_outcome(
    strategy: BisectStrategy,
    batch: &[u64],
    culprit_idx: Option<usize>,
    tests_run: usize,
) -> BisectOutcome {
    let culprit = culprit_idx.map(|i| batch[i]);
    let requeue = batch
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != culprit_idx)
        .map(|(_, pr)| *pr)
        .collect();
    BisectOutcome {
        strategy,
        culprit,
        requeue,
        tests_run,
    }
}

/// Bisect a red `batch` using `strategy` and three-state `oracle(prefix) -> PrefixVerdict`.
///
/// Rejects empty batches ([`BisectError::EmptyBatch`]) and duplicate PR numbers
/// ([`BisectError::DuplicatePr`]) before invoking `oracle`.
pub fn bisect_red_batch<F>(
    batch: &[u64],
    strategy: BisectStrategy,
    mut oracle: F,
) -> Result<BisectOutcome, BisectError>
where
    F: FnMut(&[u64]) -> PrefixVerdict,
{
    validate_batch(batch)?;
    match strategy {
        BisectStrategy::ParallelPrefix => {
            let prefixes = plan_parallel_prefixes(batch)?;
            let verdicts: Vec<PrefixVerdict> = prefixes.into_iter().map(&mut oracle).collect();
            resolve_parallel_verdicts(batch, &verdicts)
        }
        BisectStrategy::Binary => bisect_binary(batch, oracle),
    }
}

fn bisect_binary<F>(batch: &[u64], mut oracle: F) -> Result<BisectOutcome, BisectError>
where
    F: FnMut(&[u64]) -> PrefixVerdict,
{
    let mut lo = 0usize;
    let mut hi = batch.len() - 1;
    let mut tests_run = 0usize;
    let mut confirmed_red = false;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        tests_run += 1;
        match oracle(&batch[..=mid]) {
            PrefixVerdict::Green => lo = mid + 1,
            PrefixVerdict::Red => {
                hi = mid;
                confirmed_red = true;
            }
            PrefixVerdict::Inconclusive => {
                return Err(BisectError::Inconclusive {
                    prefix_len: mid + 1,
                });
            }
        }
    }
    if !confirmed_red {
        tests_run += 1;
        match oracle(batch) {
            PrefixVerdict::Green => {
                return Ok(build_outcome(
                    BisectStrategy::Binary,
                    batch,
                    None,
                    tests_run,
                ));
            }
            PrefixVerdict::Red => {}
            PrefixVerdict::Inconclusive => {
                return Err(BisectError::Inconclusive {
                    prefix_len: batch.len(),
                });
            }
        }
    }
    Ok(build_outcome(
        BisectStrategy::Binary,
        batch,
        Some(lo),
        tests_run,
    ))
}

#[cfg(test)]
mod tests {
    use super::{BisectStrategy as S, PrefixVerdict as V, *};

    #[test]
    fn c16_bisect_finds_every_culprit_position_for_b_1_to_16() {
        for b in 1..=16usize {
            let batch: Vec<u64> = (100..100 + b as u64).collect();
            for (culprit_pos, &culprit_pr) in batch.iter().enumerate() {
                let oracle = |prefix: &[u64]| {
                    if prefix.contains(&culprit_pr) {
                        V::Red
                    } else {
                        V::Green
                    }
                };
                let pp = bisect_red_batch(&batch, S::ParallelPrefix, oracle).expect("pp");
                let bin = bisect_red_batch(&batch, S::Binary, oracle).expect("bin");
                assert_eq!(pp.culprit, Some(culprit_pr));
                assert_eq!(bin.culprit, Some(culprit_pr));
                assert_eq!(pp.requeue, bin.requeue);
                assert_eq!(pp.requeue.len(), b - 1);
                assert!(!pp.requeue.contains(&culprit_pr));
                assert_eq!(pp.tests_run, b);
                let max_bin = if b == 1 {
                    1
                } else {
                    (b - 1).ilog2() as usize + 2
                };
                let min_bin = if b == 1 { 1 } else { b.ilog2() as usize };
                assert!(bin.tests_run >= min_bin && bin.tests_run <= max_bin);
                if culprit_pos + 1 < b {
                    assert!(pp.requeue[culprit_pos] > culprit_pr);
                }
            }
        }
    }

    #[test]
    fn green_flake_inconclusive_multi_culprit_interaction_and_non_monotonic() {
        // Green/flaky batch ejects no PR for any b in 1..=16
        for b in 1..=16usize {
            let batch: Vec<u64> = (1..=b as u64).collect();
            for strat in [S::ParallelPrefix, S::Binary] {
                let out = bisect_red_batch(&batch, strat, |_| V::Green).expect("green");
                assert_eq!(out.culprit, None);
                assert_eq!(out.requeue, batch);
            }
        }
        // Inconclusive aborts without ejecting
        assert_eq!(
            bisect_red_batch(&[1, 2, 3], S::Binary, |_| V::Inconclusive),
            Err(BisectError::Inconclusive { prefix_len: 2 })
        );
        assert_eq!(
            bisect_red_batch(&[1, 2, 3], S::ParallelPrefix, |_| V::Inconclusive),
            Err(BisectError::Inconclusive { prefix_len: 1 })
        );
        // Multi-culprit: ejects earliest culprit, requeues later culprit in original order
        let multi = [10, 20, 30, 40];
        let multi_oracle = |p: &[u64]| {
            if p.contains(&20) || p.contains(&40) {
                V::Red
            } else {
                V::Green
            }
        };
        for strat in [S::ParallelPrefix, S::Binary] {
            let out = bisect_red_batch(&multi, strat, multi_oracle).expect("multi");
            assert_eq!(out.culprit, Some(20));
            assert_eq!(out.requeue, vec![10, 30, 40]);
        }
        // Interaction failure: red only when both 2 and 5 are present -> blames 5
        let inter = [1, 2, 3, 4, 5, 6];
        let inter_oracle = |p: &[u64]| {
            if p.contains(&2) && p.contains(&5) {
                V::Red
            } else {
                V::Green
            }
        };
        for strat in [S::ParallelPrefix, S::Binary] {
            let out = bisect_red_batch(&inter, strat, inter_oracle).expect("inter");
            assert_eq!(out.culprit, Some(5));
        }
        // Non-monotonic: [1] red, [1,2] and [1,2,3] green, [1,2,3,4] red
        let nm = [1, 2, 3, 4];
        let nm_oracle = |p: &[u64]| match p.len() {
            1 | 4 => V::Red,
            _ => V::Green,
        };
        assert_eq!(
            bisect_red_batch(&nm, S::ParallelPrefix, nm_oracle)
                .expect("pp")
                .culprit,
            Some(1)
        );
        assert_eq!(
            bisect_red_batch(&nm, S::Binary, nm_oracle)
                .expect("bin")
                .culprit,
            Some(4)
        );
        // Error variants and mismatch display
        assert_eq!(
            bisect_red_batch(&[], S::Binary, |_| V::Green),
            Err(BisectError::EmptyBatch)
        );
        assert_eq!(
            resolve_parallel_verdicts(&[1, 2], &[V::Green]),
            Err(BisectError::VerdictCountMismatch {
                expected: 2,
                got: 1
            })
        );
        for err in [
            BisectError::EmptyBatch,
            BisectError::DuplicatePr(2),
            BisectError::Inconclusive { prefix_len: 2 },
            BisectError::VerdictCountMismatch {
                expected: 2,
                got: 1,
            },
        ] {
            assert!(!err.to_string().is_empty());
        }
    }

    #[test]
    fn rejects_duplicate_prs_before_invoking_oracle_across_all_entrypoints() {
        let dup = [1, 2, 2, 3];
        assert_eq!(
            plan_parallel_prefixes(&dup),
            Err(BisectError::DuplicatePr(2))
        );
        assert_eq!(
            resolve_parallel_verdicts(&dup, &[V::Green, V::Red, V::Red, V::Red]),
            Err(BisectError::DuplicatePr(2))
        );
        // Duplicate check runs before verdict-length check
        assert_eq!(
            resolve_parallel_verdicts(&dup, &[V::Green]),
            Err(BisectError::DuplicatePr(2))
        );
        for strat in [S::ParallelPrefix, S::Binary] {
            let mut calls = 0usize;
            let res = bisect_red_batch(&dup, strat, |_| {
                calls += 1;
                V::Red
            });
            assert_eq!(res, Err(BisectError::DuplicatePr(2)));
            assert_eq!(calls, 0);
        }
        assert_eq!(
            BisectError::DuplicatePr(2).to_string(),
            "cannot bisect batch containing duplicate PR #2"
        );
    }

    #[test]
    fn bisect_outcome_denies_unknown_fields() {
        let out = BisectOutcome {
            strategy: S::ParallelPrefix,
            culprit: Some(2),
            requeue: vec![1, 3],
            tests_run: 3,
        };
        let mut val = serde_json::to_value(&out).expect("val");
        val["bogus_outcome_field"] = serde_json::json!(true);
        assert!(serde_json::from_value::<BisectOutcome>(val)
            .unwrap_err()
            .to_string()
            .contains("bogus_outcome_field"));
    }
}
