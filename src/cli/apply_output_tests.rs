//! Metric threshold warnings for `forjar apply` output (split out of apply_output.rs).

use super::*;

fn config_with(dir: &Path, apply_s: Option<f64>) -> types::ForjarConfig {
    let mut config = types::ForjarConfig::default();
    config.policy.metrics_dir = Some(dir.display().to_string());
    config.policy.metrics_max_apply_duration_s = apply_s;
    config
}

fn failed_apply(took_s: u64) -> types::ApplyResult {
    types::ApplyResult {
        machine: "intel".into(),
        resources_converged: 0,
        resources_unchanged: 0,
        resources_failed: 1,
        total_duration: std::time::Duration::from_secs(took_s),
        resource_reports: Vec::new(),
    }
}

fn run(config: &types::ForjarConfig, results: &[types::ApplyResult]) -> String {
    let mut err: Vec<u8> = Vec::new();
    write_host_metric_files_to(config, results, &[], &mut err);
    String::from_utf8(err).unwrap()
}

#[test]
fn failed_apply_with_no_policy_thresholds_warns_nothing() {
    let d = std::env::temp_dir().join(format!("apply-out-unset-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let err = run(&config_with(&d, None), &[failed_apply(1)]);
    assert!(!err.contains("threshold breached"), "stderr: {err:?}");
    assert!(d.join("forjar_intel.prom").exists(), "metric file missing");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn slow_apply_over_the_set_threshold_is_warned() {
    let d = std::env::temp_dir().join(format!("apply-out-slow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let ok = types::ApplyResult {
        resources_converged: 1,
        resources_failed: 0,
        ..failed_apply(2)
    };
    let err = run(&config_with(&d, Some(0.5)), &[ok]);
    assert!(
        err.contains("Warning: metric threshold breached: intel: apply 2.0s > 0.5s"),
        "stderr: {err:?}"
    );
    let _ = std::fs::remove_dir_all(&d);
}
