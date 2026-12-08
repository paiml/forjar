//! FJ-SERVERLESS-001 M10: staged merge-queue rollout gate (sandbox -> 1 real repo -> 8 repos),
//! stopping immediately on red C-14 or C-17 and comparing measured throughput against §8.2.

use crate::core::shacl::shapes_n18_n23::{parallel_prefix_merges_per_hour, RepoCiMetrics};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Staged rollout progression for the merge queue (§10.2 M10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RolloutStage {
    Sandbox,
    SingleRepo,
    FleetEight,
}

impl RolloutStage {
    /// Minimum active repositories required to graduate from this stage.
    pub fn min_repos(self) -> usize {
        match self {
            Self::Sandbox | Self::SingleRepo => 1,
            Self::FleetEight => 8,
        }
    }

    /// Next rollout stage, or `None` once fleet-wide rollout is complete.
    pub fn next(self) -> Option<Self> {
        match self {
            Self::Sandbox => Some(Self::SingleRepo),
            Self::SingleRepo => Some(Self::FleetEight),
            Self::FleetEight => None,
        }
    }
}

/// Measured rollout window metrics compared against the §8.2 throughput model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RolloutObservation {
    pub stage: RolloutStage,
    pub repos_active: usize,
    pub measured_merges_per_hour: f64,
    pub api_calls_per_hour: u64,
    pub baseline_api_calls_per_hour: u64,
    pub c14_violations: u64,
    pub c17_violations: u64,
    pub repo_metrics: RepoCiMetrics,
    pub batch_size: u32,
    pub speculation_depth: u32,
}

/// Rollout gate decision produced by [`evaluate_rollout_gate`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RolloutDecision {
    Advance {
        next_stage: RolloutStage,
        predicted_merges_per_hour: f64,
        api_call_reduction_pct: f64,
    },
    Complete {
        predicted_merges_per_hour: f64,
        api_call_reduction_pct: f64,
    },
    Hold {
        reasons: Vec<String>,
        predicted_merges_per_hour: f64,
    },
    Halt {
        reasons: Vec<String>,
    },
}

impl fmt::Display for RolloutDecision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Advance {
                next_stage,
                predicted_merges_per_hour,
                api_call_reduction_pct,
            } => write!(
                f,
                "ADVANCE to {next_stage:?} (predicted={predicted_merges_per_hour:.2}/h, api_reduction={api_call_reduction_pct:.1}%)"
            ),
            Self::Complete {
                predicted_merges_per_hour,
                api_call_reduction_pct,
            } => write!(
                f,
                "COMPLETE fleet rollout (predicted={predicted_merges_per_hour:.2}/h, api_reduction={api_call_reduction_pct:.1}%)"
            ),
            Self::Hold {
                reasons,
                predicted_merges_per_hour,
            } => write!(
                f,
                "HOLD (predicted={predicted_merges_per_hour:.2}/h): {}",
                reasons.join("; ")
            ),
            Self::Halt { reasons } => write!(f, "HALT: {}", reasons.join("; ")),
        }
    }
}

/// Evaluate whether the merge-queue rollout may advance, hold, or halt.
///
/// Rules:
/// - Any C-14 or C-17 violation immediately returns [`RolloutDecision::Halt`].
/// - Invalid/non-finite throughput ratio or model, insufficient active repos, or
///   measured throughput below `predicted * min_throughput_ratio` returns [`RolloutDecision::Hold`].
/// - Otherwise advances (`Sandbox -> SingleRepo -> FleetEight`) or returns `Complete`.
pub fn evaluate_rollout_gate(
    obs: &RolloutObservation,
    min_throughput_ratio: f64,
) -> RolloutDecision {
    let mut halt_reasons = Vec::new();
    if obs.c14_violations > 0 {
        halt_reasons.push(format!("C-14 red ({} violations)", obs.c14_violations));
    }
    if obs.c17_violations > 0 {
        halt_reasons.push(format!("C-17 red ({} violations)", obs.c17_violations));
    }
    if !halt_reasons.is_empty() {
        return RolloutDecision::Halt {
            reasons: halt_reasons,
        };
    }

    let predicted =
        parallel_prefix_merges_per_hour(&obs.repo_metrics, obs.batch_size, obs.speculation_depth);
    let mut hold_reasons = Vec::new();
    if !min_throughput_ratio.is_finite()
        || min_throughput_ratio <= 0.0
        || min_throughput_ratio > 1.0
    {
        hold_reasons.push(format!(
            "invalid min_throughput_ratio {min_throughput_ratio} (must be in (0, 1])"
        ));
    }
    if !obs.measured_merges_per_hour.is_finite() || obs.measured_merges_per_hour < 0.0 {
        hold_reasons.push("non-finite or negative measured_merges_per_hour".into());
    }
    if predicted <= 0.0 {
        hold_reasons.push("throughput model predicted <= 0 merges/h".into());
    }
    if obs.repos_active < obs.stage.min_repos() {
        hold_reasons.push(format!(
            "active repos {} < stage minimum {}",
            obs.repos_active,
            obs.stage.min_repos()
        ));
    }
    if hold_reasons.is_empty() && obs.measured_merges_per_hour < predicted * min_throughput_ratio {
        hold_reasons.push(format!(
            "measured {:.2}/h < {:.2}/h ({:.0}% of §8.2 model {:.2}/h)",
            obs.measured_merges_per_hour,
            predicted * min_throughput_ratio,
            min_throughput_ratio * 100.0,
            predicted
        ));
    }
    if !hold_reasons.is_empty() {
        return RolloutDecision::Hold {
            reasons: hold_reasons,
            predicted_merges_per_hour: predicted,
        };
    }

    let api_call_reduction_pct = if obs.baseline_api_calls_per_hour == 0 {
        0.0
    } else {
        (1.0 - (obs.api_calls_per_hour as f64 / obs.baseline_api_calls_per_hour as f64)) * 100.0
    };
    match obs.stage.next() {
        Some(next_stage) => RolloutDecision::Advance {
            next_stage,
            predicted_merges_per_hour: predicted,
            api_call_reduction_pct,
        },
        None => RolloutDecision::Complete {
            predicted_merges_per_hour: predicted,
            api_call_reduction_pct,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good_obs(stage: RolloutStage, repos_active: usize) -> RolloutObservation {
        let metrics = RepoCiMetrics {
            repo: "paiml/forjar".into(),
            check_wall_minutes: 10.0,
            pr_failure_rate: 0.05,
        };
        let pred = parallel_prefix_merges_per_hour(&metrics, 4, 2);
        RolloutObservation {
            stage,
            repos_active,
            measured_merges_per_hour: pred * 0.92,
            api_calls_per_hour: 120,
            baseline_api_calls_per_hour: 600,
            c14_violations: 0,
            c17_violations: 0,
            repo_metrics: metrics,
            batch_size: 4,
            speculation_depth: 2,
        }
    }

    #[test]
    fn progresses_sandbox_to_single_to_fleet_eight_and_computes_api_reduction() {
        let d1 = evaluate_rollout_gate(&good_obs(RolloutStage::Sandbox, 1), 0.8);
        assert!(matches!(
            d1,
            RolloutDecision::Advance {
                next_stage: RolloutStage::SingleRepo,
                api_call_reduction_pct,
                ..
            } if (api_call_reduction_pct - 80.0).abs() < 1e-6
        ));
        let d2 = evaluate_rollout_gate(&good_obs(RolloutStage::SingleRepo, 1), 0.8);
        assert!(matches!(
            d2,
            RolloutDecision::Advance {
                next_stage: RolloutStage::FleetEight,
                ..
            }
        ));
        let d3 = evaluate_rollout_gate(&good_obs(RolloutStage::FleetEight, 8), 0.8);
        assert!(matches!(d3, RolloutDecision::Complete { .. }));
        assert!(!d1.to_string().is_empty());
        assert!(!d3.to_string().is_empty());
    }

    #[test]
    fn halts_on_red_c14_or_c17_and_holds_on_low_throughput_or_repo_count() {
        let mut red_c14 = good_obs(RolloutStage::Sandbox, 1);
        red_c14.c14_violations = 1;
        let h1 = evaluate_rollout_gate(&red_c14, 0.8);
        assert!(matches!(h1, RolloutDecision::Halt { ref reasons } if reasons[0].contains("C-14")));
        assert!(h1.to_string().starts_with("HALT:"));

        let mut red_c17 = good_obs(RolloutStage::SingleRepo, 1);
        red_c17.c17_violations = 2;
        assert!(matches!(
            evaluate_rollout_gate(&red_c17, 0.8),
            RolloutDecision::Halt { ref reasons } if reasons[0].contains("C-17")
        ));

        let mut slow = good_obs(RolloutStage::SingleRepo, 1);
        slow.measured_merges_per_hour = 1.0;
        let hold1 = evaluate_rollout_gate(&slow, 0.8);
        assert!(matches!(hold1, RolloutDecision::Hold { .. }));
        assert!(hold1.to_string().starts_with("HOLD"));

        let few_repos = good_obs(RolloutStage::FleetEight, 5);
        assert!(matches!(
            evaluate_rollout_gate(&few_repos, 0.8),
            RolloutDecision::Hold { ref reasons, .. } if reasons[0].contains("active repos 5 < stage minimum 8")
        ));

        assert!(matches!(
            evaluate_rollout_gate(&good_obs(RolloutStage::Sandbox, 1), f64::NAN),
            RolloutDecision::Hold { .. }
        ));
    }
}
