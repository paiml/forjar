//! FJ-SERVERLESS-001 M01 / §8.2: empirical measurement of per-repository CI wall time `T` and
//! failure probability `f` plus merge-queue throughput modeling (binary vs parallel-prefix bisect).

use serde::{Deserialize, Serialize};
use std::fmt;

/// Target per-repository merge rate from FJ-SERVERLESS-001 §8.2 (merges/hour/repo).
pub const TARGET_MERGES_PER_HOUR_PER_REPO: f64 = 20.0;

/// Maximum batch size permitted by N19.
pub const MAX_BATCH_SIZE: u32 = 16;

/// Maximum speculation depth permitted by N19.
pub const MAX_SPECULATION_DEPTH: u32 = 4;

/// Bisect strategy modeled in FJ-SERVERLESS-001 §8.2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BisectMode {
    Binary,
    ParallelPrefix,
}

/// One historical CI run sample used to measure `T` (wall time) and `f` (failure rate).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CiRunSample {
    pub duration_secs: u64,
    pub passed: bool,
}

/// Empirical per-repository CI timing and failure rate measured from historical runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoCiMetrics {
    pub repo: String,
    pub sample_count: usize,
    pub failed_count: usize,
    pub mean_wall_min: f64,
    pub p50_wall_min: f64,
    pub p95_wall_min: f64,
    pub failure_rate: f64,
}

/// Input parameters for the FJ-SERVERLESS-001 §8.2 throughput model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThroughputParams {
    pub wall_time_min: f64,
    pub failure_rate: f64,
    pub batch_size: u32,
    pub speculation_depth: u32,
    pub bisect: BisectMode,
}

/// Output row computed by the FJ-SERVERLESS-001 §8.2 throughput formulas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThroughputEstimate {
    pub p_batch_green: f64,
    pub expected_merged_per_batch: f64,
    pub time_per_batch_min: f64,
    pub runs_per_batch: f64,
    pub merges_per_hour_upper_bound: f64,
    pub ci_runs_per_merge: f64,
    pub meets_target: bool,
}

/// Typed errors for M01 CI metric measurement and §8.2 throughput estimation.
#[derive(Debug, Clone, PartialEq)]
pub enum ThroughputError {
    BlankRepo,
    EmptySamples,
    ZeroDurationSample { index: usize },
    InvalidWallTime(f64),
    InvalidFailureRate(f64),
    InvalidBatchSize(u32),
    InvalidSpeculationDepth(u32),
}

impl fmt::Display for ThroughputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BlankRepo => f.write_str("repository name must not be blank"),
            Self::EmptySamples => f.write_str("at least one CI run sample is required"),
            Self::ZeroDurationSample { index } => {
                write!(f, "CI run sample at index {index} has duration_secs == 0")
            }
            Self::InvalidWallTime(t) => write!(f, "wall_time_min must be finite and > 0, got {t}"),
            Self::InvalidFailureRate(r) => {
                write!(f, "failure_rate must be finite in [0.0, 1.0), got {r}")
            }
            Self::InvalidBatchSize(b) => {
                write!(f, "batch_size {b} must be in 1..={MAX_BATCH_SIZE}")
            }
            Self::InvalidSpeculationDepth(d) => {
                write!(
                    f,
                    "speculation_depth {d} must be in 1..={MAX_SPECULATION_DEPTH}"
                )
            }
        }
    }
}

impl std::error::Error for ThroughputError {}

/// Measure empirical `T` (mean/p50/p95 wall time in minutes) and `f` (failure fraction)
/// for `repo` from historical CI run samples.
pub fn measure_repo_ci_metrics(
    repo: &str,
    samples: &[CiRunSample],
) -> Result<RepoCiMetrics, ThroughputError> {
    let trimmed = repo.trim();
    if trimmed.is_empty() {
        return Err(ThroughputError::BlankRepo);
    }
    if samples.is_empty() {
        return Err(ThroughputError::EmptySamples);
    }
    let mut durations = Vec::with_capacity(samples.len());
    let mut total_secs: u128 = 0;
    let mut failed_count: usize = 0;
    for (index, s) in samples.iter().enumerate() {
        if s.duration_secs == 0 {
            return Err(ThroughputError::ZeroDurationSample { index });
        }
        durations.push(s.duration_secs);
        total_secs += u128::from(s.duration_secs);
        if !s.passed {
            failed_count += 1;
        }
    }
    durations.sort_unstable();
    let n = samples.len();
    let mean_wall_min = (total_secs as f64) / (n as f64) / 60.0;
    let p50_wall_min = nearest_rank_percentile(&durations, 50) as f64 / 60.0;
    let p95_wall_min = nearest_rank_percentile(&durations, 95) as f64 / 60.0;
    let failure_rate = (failed_count as f64) / (n as f64);
    Ok(RepoCiMetrics {
        repo: trimmed.to_owned(),
        sample_count: n,
        failed_count,
        mean_wall_min,
        p50_wall_min,
        p95_wall_min,
        failure_rate,
    })
}

fn nearest_rank_percentile(sorted: &[u64], pct: usize) -> u64 {
    let n = sorted.len();
    let rank = (pct * n).div_ceil(100).clamp(1, n);
    sorted[rank - 1]
}

fn ceil_log2(b: u32) -> u32 {
    if b <= 1 {
        0
    } else {
        u32::BITS - (b - 1).leading_zeros()
    }
}

/// Evaluate the FJ-SERVERLESS-001 §8.2 throughput formulas for a merge-queue configuration.
///
/// Formulas (§8.2):
/// - `P(batch green) = (1 - f)^b`
/// - `expected_merged_per_batch = b * (1 - f)`
/// - Binary bisect: `time = T * (1 + (1 - P) * ceil(log2 b))`, `runs = 1 + (1 - P) * ceil(log2 b)`
/// - Parallel prefix: `time = T * (1 + (1 - P))` for `b > 1` (or `T` for `b == 1`),
///   `runs = 1 + (1 - P) * (b - 1)`
/// - `merges_per_hour_upper_bound = d * expected_merged_per_batch * 60 / time_per_batch_min`
/// - `ci_runs_per_merge = runs_per_batch / expected_merged_per_batch`
pub fn estimate_throughput(p: ThroughputParams) -> Result<ThroughputEstimate, ThroughputError> {
    if !p.wall_time_min.is_finite() || p.wall_time_min <= 0.0 {
        return Err(ThroughputError::InvalidWallTime(p.wall_time_min));
    }
    if !p.failure_rate.is_finite() || !(0.0..1.0).contains(&p.failure_rate) {
        return Err(ThroughputError::InvalidFailureRate(p.failure_rate));
    }
    if !(1..=MAX_BATCH_SIZE).contains(&p.batch_size) {
        return Err(ThroughputError::InvalidBatchSize(p.batch_size));
    }
    if !(1..=MAX_SPECULATION_DEPTH).contains(&p.speculation_depth) {
        return Err(ThroughputError::InvalidSpeculationDepth(
            p.speculation_depth,
        ));
    }
    let b = p.batch_size;
    let p_green = (1.0 - p.failure_rate).powi(b as i32);
    let p_red = 1.0 - p_green;
    let expected_merged = f64::from(b) * (1.0 - p.failure_rate);
    let (time_mult, runs_per_batch) = match p.bisect {
        BisectMode::Binary => {
            let rounds = f64::from(ceil_log2(b));
            let mult = 1.0 + p_red * rounds;
            (mult, mult)
        }
        BisectMode::ParallelPrefix => {
            let extra_wall = if b == 1 { 0.0 } else { p_red };
            let runs = 1.0 + p_red * f64::from(b - 1);
            (1.0 + extra_wall, runs)
        }
    };
    let time_per_batch_min = p.wall_time_min * time_mult;
    let merges_per_hour_upper_bound =
        f64::from(p.speculation_depth) * expected_merged * 60.0 / time_per_batch_min;
    if !time_per_batch_min.is_finite() || !merges_per_hour_upper_bound.is_finite() {
        return Err(ThroughputError::InvalidWallTime(p.wall_time_min));
    }
    let ci_runs_per_merge = runs_per_batch / expected_merged;
    Ok(ThroughputEstimate {
        p_batch_green: p_green,
        expected_merged_per_batch: expected_merged,
        time_per_batch_min,
        runs_per_batch,
        merges_per_hour_upper_bound,
        ci_runs_per_merge,
        meets_target: merges_per_hour_upper_bound >= TARGET_MERGES_PER_HOUR_PER_REPO,
    })
}

#[cfg(test)]
#[path = "mq_throughput_tests.rs"]
mod tests;
