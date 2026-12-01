//! #1453: `forjar promote` records its outcome in `state/<target>/events.jsonl`.
use super::promote::cmd_promote;
use std::path::PathBuf;

const CFG: &str = r#"
version: "1.0"
name: test
machines:
  m1:
    hostname: m1
    addr: 127.0.0.1
resources:
  pkg:
    type: package
    machine: m1
    provider: apt
    packages: [curl]
environments:
  dev:
    description: dev
  prod:
    description: prod
    promotion:
      from: dev
      gates:
        - script: "{GATE}"
"#;

fn write_cfg(dir: &std::path::Path, gate: &str) -> PathBuf {
    let cfg = dir.join("forjar.yaml");
    std::fs::write(&cfg, CFG.replace("{GATE}", gate)).unwrap();
    cfg
}

fn events(dir: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(dir.join("state").join("prod").join("events.jsonl")).ok()
}

/// #1453: a promotion that passes its gates appends `promotion_completed`.
#[test]
fn promote_appends_promotion_completed_event() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(dir.path(), "true");
    cmd_promote(&cfg, "prod", false, false, false).unwrap();
    let log = events(dir.path()).expect("events.jsonl written");
    assert!(log.contains("promotion_completed"), "{log}");
    assert!(log.contains("\"success\":true"), "{log}");
}

/// #1453: a dry run evaluates the gates and writes nothing.
#[test]
fn promote_dry_run_writes_no_event() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(dir.path(), "true");
    cmd_promote(&cfg, "prod", false, true, false).unwrap();
    assert!(events(dir.path()).is_none());
}

/// #1453: a blocked promotion is recorded as a failed `promotion_completed`.
#[test]
fn promote_blocked_records_failure_event() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = write_cfg(dir.path(), "false");
    assert!(cmd_promote(&cfg, "prod", false, false, false).is_err());
    let log = events(dir.path()).expect("events.jsonl written");
    assert!(log.contains("\"success\":false"), "{log}");
}
