//! FJ-SERVERLESS-001 M10: staged merge-queue rollout gate (sandbox -> 1 real repo -> 8 repos),
//! stopping immediately on red C-14 or C-17 and comparing measured per-repo throughput against
//! the §8.2 model (`parallel_prefix_merges_per_hour`).
//!
//! Note: `api_call_reduction_pct` is reported for rollout observability; an unmeasured baseline
//! (`baseline_api_calls_per_hour == 0`) holds the rollout (UNMEASURED is FAILING).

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

/// Measured rollout window metrics (per-repo minimum across active repos in the stage)
/// compared against the §8.2 throughput model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
#[serde(rename_all = "snake_case")]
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

fn collect_halt_reasons(obs: &RolloutObservation) -> Vec<String> {
    let mut reasons = Vec::new();
    if obs.c14_violations > 0 {
        reasons.push(format!("C-14 red ({} violations)", obs.c14_violations));
    }
    if obs.c17_violations > 0 {
        reasons.push(format!("C-17 red ({} violations)", obs.c17_violations));
    }
    reasons
}

fn invalid_ratio(r: f64) -> bool {
    !r.is_finite() || r <= 0.0 || r > 1.0
}

fn collect_hold_reasons(
    obs: &RolloutObservation,
    predicted: f64,
    min_throughput_ratio: f64,
) -> Vec<String> {
    let mut reasons = Vec::new();
    let mut can_compare_throughput = true;
    if obs.repo_metrics.repo.trim().is_empty() {
        reasons.push("blank repo in repo_metrics".into());
    }
    if invalid_ratio(min_throughput_ratio) {
        can_compare_throughput = false;
        reasons.push(format!(
            "config: invalid min_throughput_ratio {min_throughput_ratio} (must be in (0, 1])"
        ));
    }
    if !obs.measured_merges_per_hour.is_finite() || obs.measured_merges_per_hour < 0.0 {
        can_compare_throughput = false;
        reasons.push("non-finite or negative measured_merges_per_hour".into());
    }
    if !predicted.is_finite() || predicted <= 0.0 {
        can_compare_throughput = false;
        reasons.push("throughput model predicted non-finite or <= 0 merges/h".into());
    }
    if obs.baseline_api_calls_per_hour == 0 {
        reasons.push("unmeasured baseline_api_calls_per_hour (0)".into());
    }
    if obs.repos_active < obs.stage.min_repos() {
        reasons.push(format!(
            "active repos {} < stage minimum {}",
            obs.repos_active,
            obs.stage.min_repos()
        ));
    }
    if can_compare_throughput && obs.measured_merges_per_hour < predicted * min_throughput_ratio {
        reasons.push(format!(
            "measured {:.2}/h < {:.2}/h ({:.0}% of §8.2 model {:.2}/h)",
            obs.measured_merges_per_hour,
            predicted * min_throughput_ratio,
            min_throughput_ratio * 100.0,
            predicted
        ));
    }
    reasons
}

fn api_call_reduction_pct(obs: &RolloutObservation) -> f64 {
    (1.0 - (obs.api_calls_per_hour as f64 / obs.baseline_api_calls_per_hour as f64)) * 100.0
}

/// Evaluate whether the merge-queue rollout may advance, hold, or halt.
///
/// Rules:
/// - Any C-14 or C-17 violation immediately returns [`RolloutDecision::Halt`].
/// - Blank `repo_metrics.repo`, non-finite or `<= 0` model prediction, invalid
///   `min_throughput_ratio`, unmeasured API baseline (`0`), insufficient active repos, or
///   measured throughput below `predicted * min_throughput_ratio` (evaluated whenever the ratio,
///   measured rate, and model prediction are valid, even if orthogonal hold reasons also apply)
///   returns [`RolloutDecision::Hold`].
/// - Otherwise advances (`Sandbox -> SingleRepo -> FleetEight`) or returns `Complete`.
pub fn evaluate_rollout_gate(
    obs: &RolloutObservation,
    min_throughput_ratio: f64,
) -> RolloutDecision {
    let halt = collect_halt_reasons(obs);
    if !halt.is_empty() {
        return RolloutDecision::Halt { reasons: halt };
    }
    let predicted =
        parallel_prefix_merges_per_hour(&obs.repo_metrics, obs.batch_size, obs.speculation_depth);
    let hold = collect_hold_reasons(obs, predicted, min_throughput_ratio);
    if !hold.is_empty() {
        return RolloutDecision::Hold {
            reasons: hold,
            predicted_merges_per_hour: if predicted.is_finite() {
                predicted
            } else {
                0.0
            },
        };
    }
    let reduction = api_call_reduction_pct(obs);
    match obs.stage.next() {
        Some(next_stage) => RolloutDecision::Advance {
            next_stage,
            predicted_merges_per_hour: predicted,
            api_call_reduction_pct: reduction,
        },
        None => RolloutDecision::Complete {
            predicted_merges_per_hour: predicted,
            api_call_reduction_pct: reduction,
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
    fn progresses_stages_accepts_exact_threshold_and_formats_display() {
        let mut exact = good_obs(RolloutStage::Sandbox, 1);
        let pred = parallel_prefix_merges_per_hour(&exact.repo_metrics, 4, 2);
        exact.measured_merges_per_hour = pred;
        let d1 = evaluate_rollout_gate(&exact, 1.0);
        assert!(matches!(
            d1,
            RolloutDecision::Advance {
                next_stage: RolloutStage::SingleRepo,
                api_call_reduction_pct,
                ..
            } if (api_call_reduction_pct - 80.0).abs() < 1e-6
        ));
        assert!(d1.to_string().contains("ADVANCE to SingleRepo"));
        assert!(d1.to_string().contains("api_reduction=80.0%"));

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
        assert!(d3.to_string().starts_with("COMPLETE fleet rollout"));
    }

    #[test]
    fn halts_on_red_c14_c17_and_holds_on_all_boundary_and_unmeasured_cases() {
        let mut both_red = good_obs(RolloutStage::Sandbox, 1);
        both_red.c14_violations = 1;
        both_red.c17_violations = 2;
        let h = evaluate_rollout_gate(&both_red, 0.8);
        assert!(matches!(h, RolloutDecision::Halt { ref reasons } if reasons.len() == 2));
        assert!(h.to_string().contains("C-14 red"));
        assert!(h.to_string().contains("C-17 red"));

        // Invalid ratios: NaN, 0.0, 1.5, Inf
        for bad_ratio in [f64::NAN, 0.0, 1.5, f64::INFINITY] {
            assert!(matches!(
                evaluate_rollout_gate(&good_obs(RolloutStage::Sandbox, 1), bad_ratio),
                RolloutDecision::Hold { ref reasons, .. } if reasons[0].starts_with("config:")
            ));
        }

        // Non-finite / negative / zero measured throughput, zero baseline, NaN & zero model, low repos
        let mut neg = good_obs(RolloutStage::Sandbox, 1);
        neg.measured_merges_per_hour = -1.0;
        assert!(matches!(
            evaluate_rollout_gate(&neg, 0.8),
            RolloutDecision::Hold { ref reasons, .. } if reasons[0].contains("non-finite or negative")
        ));

        let mut zero_m = good_obs(RolloutStage::Sandbox, 1);
        zero_m.measured_merges_per_hour = 0.0;
        assert!(matches!(
            evaluate_rollout_gate(&zero_m, 0.8),
            RolloutDecision::Hold { ref reasons, .. }
                if reasons.len() == 1 && reasons[0].contains("of §8.2 model")
        ));

        let mut inf_m = good_obs(RolloutStage::Sandbox, 1);
        inf_m.measured_merges_per_hour = f64::INFINITY;
        assert!(matches!(
            evaluate_rollout_gate(&inf_m, 0.8),
            RolloutDecision::Hold { ref reasons, .. } if reasons[0].contains("non-finite or negative")
        ));

        let mut zero_base = good_obs(RolloutStage::Sandbox, 1);
        zero_base.baseline_api_calls_per_hour = 0;
        assert!(matches!(
            evaluate_rollout_gate(&zero_base, 0.8),
            RolloutDecision::Hold { ref reasons, .. } if reasons[0].contains("unmeasured")
        ));

        let mut nan_model = good_obs(RolloutStage::Sandbox, 1);
        nan_model.repo_metrics.pr_failure_rate = f64::NAN;
        assert!(matches!(
            evaluate_rollout_gate(&nan_model, 0.8),
            RolloutDecision::Hold { ref reasons, predicted_merges_per_hour }
                if predicted_merges_per_hour == 0.0
                    && reasons.iter().any(|r| r.contains("throughput model"))
        ));

        let mut zero_batch = good_obs(RolloutStage::Sandbox, 1);
        zero_batch.batch_size = 0;
        assert!(matches!(
            evaluate_rollout_gate(&zero_batch, 0.8),
            RolloutDecision::Hold { ref reasons, predicted_merges_per_hour }
                if predicted_merges_per_hour == 0.0
                    && reasons.iter().any(|r| r.contains("throughput model"))
        ));

        let mut slow = good_obs(RolloutStage::SingleRepo, 1);
        slow.measured_merges_per_hour = 1.0;
        let hold_slow = evaluate_rollout_gate(&slow, 0.8);
        assert!(matches!(hold_slow, RolloutDecision::Hold { .. }));
        assert!(hold_slow.to_string().contains("80% of §8.2 model"));

        let few_repos = good_obs(RolloutStage::FleetEight, 5);
        assert!(matches!(
            evaluate_rollout_gate(&few_repos, 0.8),
            RolloutDecision::Hold { ref reasons, .. } if reasons[0].contains("active repos 5 < stage minimum 8")
        ));

        // Blank repo_metrics.repo holds even when throughput and baseline are healthy
        for blank in ["", "   "] {
            let mut blank_repo = good_obs(RolloutStage::Sandbox, 1);
            blank_repo.repo_metrics.repo = blank.into();
            assert!(matches!(
                evaluate_rollout_gate(&blank_repo, 0.8),
                RolloutDecision::Hold { ref reasons, .. }
                    if reasons == &vec!["blank repo in repo_metrics".to_owned()]
            ));
        }

        // Orthogonal hold reasons (unmeasured baseline or low active repos) do NOT mask throughput shortfall
        let mut unmeasured_and_slow = good_obs(RolloutStage::FleetEight, 5);
        unmeasured_and_slow.baseline_api_calls_per_hour = 0;
        unmeasured_and_slow.measured_merges_per_hour = 0.5;
        assert!(matches!(
            evaluate_rollout_gate(&unmeasured_and_slow, 0.8),
            RolloutDecision::Hold { ref reasons, .. }
                if reasons.len() == 3
                    && reasons.iter().any(|r| r.contains("unmeasured"))
                    && reasons.iter().any(|r| r.contains("active repos 5 < stage minimum 8"))
                    && reasons.iter().any(|r| r.contains("of §8.2 model"))
        ));

        // Invalid numeric inputs suppress nonsensical throughput comparison across all 3 guards
        let mut neg_and_zero_base = good_obs(RolloutStage::Sandbox, 1);
        neg_and_zero_base.measured_merges_per_hour = -1.0;
        neg_and_zero_base.baseline_api_calls_per_hour = 0;
        assert!(matches!(
            evaluate_rollout_gate(&neg_and_zero_base, 0.8),
            RolloutDecision::Hold { ref reasons, .. }
                if reasons.len() == 2 && !reasons.iter().any(|r| r.contains("of §8.2 model"))
        ));

        let mut slow_bad_ratio = good_obs(RolloutStage::Sandbox, 1);
        slow_bad_ratio.measured_merges_per_hour = 0.5;
        assert!(matches!(
            evaluate_rollout_gate(&slow_bad_ratio, 1.5),
            RolloutDecision::Hold { ref reasons, .. }
                if reasons.len() == 1
                    && reasons[0].starts_with("config:")
                    && !reasons.iter().any(|r| r.contains("of §8.2 model"))
        ));

        let mut inf_pred = good_obs(RolloutStage::Sandbox, 1);
        inf_pred.repo_metrics.check_wall_minutes = f64::MIN_POSITIVE;
        inf_pred.measured_merges_per_hour = 1.0;
        assert!(parallel_prefix_merges_per_hour(&inf_pred.repo_metrics, 4, 2).is_infinite());
        assert!(matches!(
            evaluate_rollout_gate(&inf_pred, 0.8),
            RolloutDecision::Hold { ref reasons, predicted_merges_per_hour }
                if predicted_merges_per_hour == 0.0
                    && reasons.len() == 1
                    && reasons[0].contains("throughput model")
                    && !reasons.iter().any(|r| r.contains("of §8.2 model"))
        ));
    }

    #[test]
    fn rollout_observation_denies_unknown_fields() {
        let obs = good_obs(RolloutStage::Sandbox, 1);
        let val = serde_json::to_value(&obs).expect("serialize rollout obs");
        assert_eq!(
            serde_json::from_value::<RolloutObservation>(val.clone()).expect("valid roundtrip"),
            obs
        );
        let mut bad = val;
        bad["unexpected_obs_field"] = serde_json::json!(true);
        let err = serde_json::from_value::<RolloutObservation>(bad)
            .expect_err("unknown field on RolloutObservation must fail closed");
        assert!(
            err.to_string()
                .contains("unknown field `unexpected_obs_field`"),
            "unexpected error: {err}"
        );
    }
}
