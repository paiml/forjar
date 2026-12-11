//! Coverage tests for cli/apply_output.rs — count_results, print functions, timing.

use super::apply_output::*;
use super::apply_summary::print_apply_summary;
use crate::core::types;

fn make_result(machine: &str, converged: u32, unchanged: u32, failed: u32) -> types::ApplyResult {
    types::ApplyResult {
        machine: machine.into(),
        resources_converged: converged,
        resources_unchanged: unchanged,
        resources_failed: failed,
        resource_reports: Vec::new(),
        total_duration: std::time::Duration::from_secs_f64(1.5),
    }
}

fn make_result_with_reports(
    machine: &str,
    converged: u32,
    failed: u32,
) -> types::ApplyResult {
    let mut reports = Vec::new();
    for i in 0..converged {
        reports.push(types::ResourceReport {
            resource_id: format!("pkg-{i}"),
            resource_type: "package".into(),
            status: "converged".into(),
            duration_seconds: 0.5,
            exit_code: Some(0),
            hash: Some("abc123".into()),
            error: None,
        });
    }
    for i in 0..failed {
        reports.push(types::ResourceReport {
            resource_id: format!("fail-{i}"),
            resource_type: "service".into(),
            status: "failed".into(),
            duration_seconds: 0.1,
            exit_code: Some(1),
            hash: None,
            error: Some("exit code 1".into()),
        });
    }
    types::ApplyResult {
        machine: machine.into(),
        resources_converged: converged,
        resources_unchanged: 0,
        resources_failed: failed,
        resource_reports: reports,
        total_duration: std::time::Duration::from_secs_f64(2.0),
    }
}

// ── count_results ──

#[test]
fn count_results_empty() {
    let (c, u, f) = count_results(&[]);
    assert_eq!((c, u, f), (0, 0, 0));
}

#[test]
fn count_results_single() {
    let results = vec![make_result("web1", 5, 3, 1)];
    let (c, u, f) = count_results(&results);
    assert_eq!((c, u, f), (5, 3, 1));
}

#[test]
fn count_results_multi() {
    let results = vec![
        make_result("web1", 5, 3, 1),
        make_result("db1", 2, 0, 0),
        make_result("lb1", 1, 1, 2),
    ];
    let (c, u, f) = count_results(&results);
    assert_eq!((c, u, f), (8, 4, 3));
}

// ── print_events_output ──

#[test]
fn events_output_empty() {
    let r = print_events_output(&[]);
    assert!(r.is_ok());
}

#[test]
fn events_output_with_reports() {
    let results = vec![make_result_with_reports("web1", 2, 1)];
    let r = print_events_output(&results);
    assert!(r.is_ok());
}

// ── print_resource_report ──

#[test]
fn resource_report_empty() {
    print_resource_report(&[]);
}

#[test]
fn resource_report_with_data() {
    let results = vec![make_result_with_reports("web1", 3, 1)];
    print_resource_report(&results);
}

#[test]
fn resource_report_unchanged() {
    let mut r = make_result_with_reports("web1", 1, 0);
    r.resource_reports.push(types::ResourceReport {
        resource_id: "cfg".into(),
        resource_type: "file".into(),
        status: "unchanged".into(),
        duration_seconds: 0.0,
        exit_code: Some(0),
        hash: Some("def456".into()),
        error: None,
    });
    print_resource_report(&[r]);
}

// ── print_timing ──

#[test]
fn timing_output() {
    let parse = std::time::Duration::from_secs_f64(0.15);
    let apply = std::time::Duration::from_secs_f64(3.5);
    let total = std::time::Duration::from_secs_f64(3.65);
    print_timing(parse, apply, total);
}

// ── print_apply_summary ──

fn minimal_config() -> types::ForjarConfig {
    serde_yaml_ng::from_str(
        "version: '1.0'\nname: test-stack\nmachines: {}\nresources: {}\n"
    ).unwrap()
}

#[test]
fn summary_text_success() {
    let config = minimal_config();
    let results = vec![make_result("web1", 3, 2, 0)];
    let r = print_apply_summary(&config, &results, 3, 2, 0, 0, &[], std::time::Duration::from_secs(1), false);
    assert!(r.is_ok());
}

#[test]
fn summary_text_with_failures() {
    let config = minimal_config();
    let results = vec![make_result("web1", 3, 2, 1)];
    let r = print_apply_summary(&config, &results, 3, 2, 1, 0, &[], std::time::Duration::from_secs(1), false);
    assert!(r.is_ok());
}

#[test]
fn summary_json_success() {
    let config = minimal_config();
    let results = vec![make_result("web1", 3, 2, 0)];
    let r = print_apply_summary(&config, &results, 3, 2, 0, 0, &[], std::time::Duration::from_secs(1), true);
    assert!(r.is_ok());
}

#[test]
fn summary_json_empty() {
    let config = minimal_config();
    let r = print_apply_summary(&config, &[], 0, 0, 0, 0, &[], std::time::Duration::from_secs(0), true);
    assert!(r.is_ok());
}

#[test]
fn summary_multi_machine() {
    let config = minimal_config();
    let results = vec![
        make_result("web1", 5, 1, 0),
        make_result("db1", 2, 0, 1),
    ];
    let r = print_apply_summary(&config, &results, 7, 1, 1, 0, &[], std::time::Duration::from_secs(2), false);
    assert!(r.is_ok());
}

// FJ-129: cover the new forced_noop_count parameter — text + JSON modes.
#[test]
fn summary_with_forced_noop_text() {
    let config = minimal_config();
    let results = vec![make_result("web1", 3, 0, 0)];
    // 3 converged, 3 forced-noop ⇒ actual_changes = 0 (claim C3 holds through --force).
    let r = print_apply_summary(&config, &results, 3, 0, 0, 3, &[], std::time::Duration::from_secs(1), false);
    assert!(r.is_ok());
}

#[test]
fn summary_with_forced_noop_json() {
    let config = minimal_config();
    let results = vec![make_result("web1", 3, 0, 0)];
    let r = print_apply_summary(&config, &results, 3, 0, 0, 3, &[], std::time::Duration::from_secs(1), true);
    assert!(r.is_ok());
}

// GH-336: cover the new drift_repaired parameter — text + JSON modes, and the
// `repaired()` intersection that keeps it from over-claiming.

fn repair(machine: &str, id: &str) -> super::apply_drift::DriftRepair {
    super::apply_drift::DriftRepair {
        machine: machine.into(),
        resource_id: id.into(),
        detail: "file state changed".into(),
    }
}

fn converged_report(id: &str) -> types::ResourceReport {
    types::ResourceReport {
        resource_id: id.into(),
        resource_type: "file".into(),
        status: "converged".into(),
        duration_seconds: 0.1,
        exit_code: Some(0),
        hash: None,
        error: None,
    }
}

#[test]
fn summary_with_drift_repair_text() {
    let config = minimal_config();
    let results = vec![make_result("web1", 1, 0, 0)];
    let r = print_apply_summary(
        &config,
        &results,
        1,
        0,
        0,
        0,
        &[repair("web1", "dnsmasq-fleet-hosts")],
        std::time::Duration::from_secs(1),
        false,
    );
    assert!(r.is_ok());
}

#[test]
fn summary_with_drift_repair_json() {
    let config = minimal_config();
    let results = vec![make_result("web1", 1, 0, 0)];
    let r = print_apply_summary(
        &config,
        &results,
        1,
        0,
        0,
        0,
        &[repair("web1", "dnsmasq-fleet-hosts")],
        std::time::Duration::from_secs(1),
        true,
    );
    assert!(r.is_ok());
}

/// The whole value of the count is that it is trustworthy. An observation on a
/// resource this run did not converge — filtered out, or failed — is not a
/// repair, and must not be counted as one.
#[test]
fn repaired_keeps_only_observations_the_run_converged() {
    let mut result = make_result("web1", 1, 0, 1);
    result.resource_reports = vec![converged_report("fixed")];
    let observed = vec![
        repair("web1", "fixed"),
        repair("web1", "filtered-out"),
        repair("other-machine", "fixed"),
    ];
    let kept = super::apply_drift::repaired(&observed, std::slice::from_ref(&result));
    assert_eq!(kept.len(), 1, "only the converged observation is a repair");
    assert_eq!(kept[0].resource_id, "fixed");
    assert_eq!(kept[0].machine, "web1");
}

#[test]
fn repaired_is_empty_when_nothing_drifted() {
    let result = make_result("web1", 1, 0, 0);
    assert!(super::apply_drift::repaired(&[], std::slice::from_ref(&result)).is_empty());
}

/// A resource that drifted and then FAILED to converge is not repaired.
#[test]
fn repaired_excludes_a_resource_that_failed() {
    let mut result = make_result("web1", 0, 0, 1);
    result.resource_reports = vec![types::ResourceReport {
        status: "failed".into(),
        ..converged_report("broken")
    }];
    let observed = vec![repair("web1", "broken")];
    assert!(super::apply_drift::repaired(&observed, std::slice::from_ref(&result)).is_empty());
}

// Drift count per host, written by `write_host_metric_files`: a host counts only
// its own findings, and a resource observed twice counts once.
fn metric_drift_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("metric-drift-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn metric_drift_count_ignores_other_machines_findings() {
    let dir = metric_drift_dir("machine");
    let mut config = minimal_config();
    config.policy.metrics_dir = Some(dir.to_string_lossy().into_owned().into());
    let observed = vec![repair("a", "x"), repair("b", "y")];
    write_host_metric_files(&config, &[make_result("a", 1, 0, 0)], &observed);
    let prom = std::fs::read_to_string(dir.join("forjar_a.prom")).unwrap();
    assert!(prom.contains("forjar_drift_found{host=\"a\"} 1\n"), "{prom}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn metric_drift_count_counts_a_repeated_resource_once() {
    let dir = metric_drift_dir("dedupe");
    let mut config = minimal_config();
    config.policy.metrics_dir = Some(dir.to_string_lossy().into_owned().into());
    let observed = vec![repair("a", "x"), repair("a", "x")];
    write_host_metric_files(&config, &[make_result("a", 1, 0, 0)], &observed);
    let prom = std::fs::read_to_string(dir.join("forjar_a.prom")).unwrap();
    assert!(prom.contains("forjar_drift_found{host=\"a\"} 1\n"), "{prom}");
    let _ = std::fs::remove_dir_all(&dir);
}
