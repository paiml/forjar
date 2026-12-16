//! M23c: `forjar apply` writes `forjar_<host>.prom` into `policy.metrics_dir`.
//! A metric file that cannot be written is reported on stderr; the exit code is the apply's.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// One local file resource at `target`; `metrics` sets `policy.metrics_dir`.
fn config(dir: &Path, metrics: Option<&Path>, target: &Path) -> PathBuf {
    let policy = metrics.map_or(String::new(), |m| {
        format!("policy:\n  metrics_dir: {m:?}\n")
    });
    let cfg = dir.join("forjar.yaml");
    let yaml = format!("version: \"1.0\"\nname: t\n{policy}machines:\n  localhost:\n    hostname: localhost\n    addr: 127.0.0.1\nresources:\n  hello:\n    type: file\n    machine: localhost\n    path: {target:?}\n    content: \"hi\"\n");
    std::fs::write(&cfg, yaml).unwrap();
    cfg
}

fn apply(cfg: &Path, state: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_forjar"))
        .args(["apply", "-f"])
        .arg(cfg)
        .arg("--state-dir")
        .arg(state)
        .arg("--yes")
        .output()
        .unwrap()
}

fn ok(out: &Output) {
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
}

#[test]
fn apply_writes_the_host_metric_file_and_leaves_no_temp() {
    let root = tempfile::tempdir().unwrap();
    let metrics = root.path().join("metrics");
    let cfg = config(root.path(), Some(&metrics), &root.path().join("hello.txt"));
    ok(&apply(&cfg, &root.path().join("state")));
    let prom = std::fs::read_to_string(metrics.join("forjar_localhost.prom")).unwrap();
    assert!(prom.contains("forjar_apply_result{host=\"localhost\"} 1\n"));
    assert!(prom.contains("forjar_resources_changed{host=\"localhost\"} 1\n"));
    assert_eq!(std::fs::read_dir(&metrics).unwrap().count(), 1);
}

#[test]
fn unwritable_metric_dir_is_reported_and_apply_result_stands() {
    let root = tempfile::tempdir().unwrap();
    // A regular file where the metric directory should be: create_dir_all must fail.
    let blocker = root.path().join("blocker");
    std::fs::write(&blocker, "x").unwrap();
    let target = root.path().join("hello.txt");
    let cfg = config(root.path(), Some(&blocker.join("sub")), &target);
    let out = apply(&cfg, &root.path().join("state"));
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{err}");
    assert!(
        err.contains("host metric file not written"),
        "silent: {err}"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "hi");
}

#[test]
fn failed_apply_writes_result_zero_and_keeps_the_last_success() {
    let root = tempfile::tempdir().unwrap();
    let (metrics, state) = (root.path().join("metrics"), root.path().join("state"));
    let hello = root.path().join("hello.txt");
    ok(&apply(&config(root.path(), Some(&metrics), &hello), &state));
    // A path under a regular file cannot be created: the resource fails.
    let blocker = root.path().join("blocker");
    std::fs::write(&blocker, "x").unwrap();
    let bad = config(root.path(), Some(&metrics), &blocker.join("x"));
    assert!(!apply(&bad, &state).status.success());
    let prom = std::fs::read_to_string(metrics.join("forjar_localhost.prom")).unwrap();
    assert!(prom.contains("forjar_apply_result{host=\"localhost\"} 0\n"));
    assert!(!prom.contains("last_success_timestamp_seconds{host=\"localhost\"} 0\n"));
}

#[test]
fn no_metrics_dir_writes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("hello.txt");
    let cfg = config(root.path(), None, &target);
    ok(&apply(&cfg, &root.path().join("state")));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "hi");
    assert!(!root.path().join("metrics").exists());
}
