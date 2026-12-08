//! FJ-SERVERLESS-001 M06: merge queue batch bisect (parallel-prefix & binary),
//! culprit ejection, and FIFO preservation of innocent PRs (contract C-16).

use serde::{Deserialize, Serialize};
use std::fmt;

/// Bisect strategy declared on `merge_queue` (§8.1 / N19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BisectStrategy {
    ParallelPrefix,
    Binary,
}

/// Outcome of isolating a failing batch under C-16.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BisectOutcome {
    pub culprit: Option<u64>,
    pub requeue: Vec<u64>,
    pub tests_run: usize,
}

/// Typed error for invalid bisect invocations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BisectError {
    EmptyBatch,
}

impl fmt::Display for BisectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyBatch => f.write_str("cannot bisect an empty batch"),
        }
    }
}

impl std::error::Error for BisectError {}

/// Isolate the first failing PR in `batch` using `strategy` (`oracle(prefix) -> is_green`).
///
/// - `ParallelPrefix`: tests the `b - 1` proper prefixes; the shortest red prefix names the culprit.
/// - `Binary`: halves the search window `[lo, hi)` per round in `ceil(log2(b))` evaluations.
///
/// Innocent PRs are returned in `requeue` in their exact original order (C-16).
pub fn bisect_red_batch(
    batch: &[u64],
    strategy: BisectStrategy,
    mut oracle: impl FnMut(&[u64]) -> bool,
) -> Result<BisectOutcome, BisectError> {
    if batch.is_empty() {
        return Err(BisectError::EmptyBatch);
    }
    if batch.len() == 1 {
        return Ok(BisectOutcome {
            culprit: Some(batch[0]),
            requeue: Vec::new(),
            tests_run: 0,
        });
    }
    let (culprit_idx, tests_run) = match strategy {
        BisectStrategy::ParallelPrefix => bisect_parallel_prefix(batch, &mut oracle),
        BisectStrategy::Binary => bisect_binary(batch, &mut oracle),
    };
    let culprit = batch[culprit_idx];
    let requeue = batch
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != culprit_idx)
        .map(|(_, &pr)| pr)
        .collect();
    Ok(BisectOutcome {
        culprit: Some(culprit),
        requeue,
        tests_run,
    })
}

fn bisect_parallel_prefix(
    batch: &[u64],
    oracle: &mut impl FnMut(&[u64]) -> bool,
) -> (usize, usize) {
    let mut tests = 0usize;
    let mut first_red = None;
    for len in 1..batch.len() {
        tests += 1;
        if !oracle(&batch[..len]) && first_red.is_none() {
            first_red = Some(len - 1);
        }
    }
    (first_red.unwrap_or(batch.len() - 1), tests)
}

fn bisect_binary(batch: &[u64], oracle: &mut impl FnMut(&[u64]) -> bool) -> (usize, usize) {
    let (mut lo, mut hi, mut tests) = (0usize, batch.len() - 1, 0usize);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        tests += 1;
        if oracle(&batch[..=mid]) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    (lo, tests)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c16_bisect_finds_every_culprit_position_for_b_1_to_16() {
        for b in 1..=16usize {
            let batch: Vec<u64> = (1..=b as u64).collect();
            for culprit_pos in 0..b {
                let culprit = batch[culprit_pos];
                for strategy in [BisectStrategy::ParallelPrefix, BisectStrategy::Binary] {
                    let out =
                        bisect_red_batch(&batch, strategy, |prefix| !prefix.contains(&culprit))
                            .expect("bisect");
                    assert_eq!(
                        out.culprit,
                        Some(culprit),
                        "b={b} pos={culprit_pos} {strategy:?}"
                    );
                    let expected_requeue: Vec<u64> =
                        batch.iter().copied().filter(|&x| x != culprit).collect();
                    assert_eq!(out.requeue, expected_requeue);
                    match strategy {
                        BisectStrategy::ParallelPrefix => assert_eq!(out.tests_run, b - 1),
                        BisectStrategy::Binary => {
                            let max_steps = if b <= 1 {
                                0
                            } else {
                                (b - 1).ilog2() as usize + 1
                            };
                            assert!(out.tests_run <= max_steps);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn empty_batch_rejected_and_display_non_empty() {
        let err = bisect_red_batch(&[], BisectStrategy::Binary, |_| true).expect_err("empty");
        assert_eq!(err, BisectError::EmptyBatch);
        assert!(err.to_string().contains("empty"));
    }
}
