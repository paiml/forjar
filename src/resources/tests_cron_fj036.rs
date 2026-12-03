//! FJ-036 cron handler tests, split from tests_cron_b.rs to stay under the 500-line limit.

use super::cron::*;
use super::tests_cron_b::make_cron_resource;

// ── FJ-036: Cron resource handler tests ─────────────────────

#[test]
fn test_fj036_cron_apply_contains_schedule() {
    let mut r = make_cron_resource("nightly-backup");
    r.schedule = Some("30 2 * * *".to_string());
    r.command = Some("/opt/backup/run.sh".to_string());
    let script = apply_script(&r);
    assert!(
        script.contains("30 2 * * *"),
        "apply script must include the schedule string"
    );
    assert!(
        script.contains("/opt/backup/run.sh"),
        "apply script must include the command"
    );
}

#[test]
fn test_fj036_cron_apply_absent_removes() {
    let mut r = make_cron_resource("stale-job");
    r.state = Some("absent".to_string());
    let script = apply_script(&r);
    assert!(
        script.contains("FJ_M='# forjar:stale-job'"),
        "absent state must hand the block marker to the deletion filter"
    );
    assert!(
        script.contains("crontab -u 'root' -"),
        "absent state must reinstall filtered crontab"
    );
    // Absent must NOT contain schedule/command in the output
    assert!(
        !script.contains("0 * * * *"),
        "absent should not emit schedule"
    );
}

#[test]
fn test_fj153_cron_all_defaults() {
    let mut r = make_cron_resource("job");
    r.schedule = None;
    r.command = None;
    r.owner = None;
    r.name = None;
    let script = apply_script(&r);
    assert!(
        script.contains("* * * * *"),
        "default schedule should be every minute"
    );
    assert!(script.contains("true"), "default command should be 'true'");
    assert!(
        script.contains("crontab -u 'root'"),
        "default user should be root"
    );
}

#[test]
fn test_fj153_cron_no_name_check() {
    let mut r = make_cron_resource("placeholder");
    r.name = None;
    let script = check_script(&r);
    assert!(script.contains("forjar:unknown"));
}

#[test]
fn test_fj153_cron_absent_all_defaults() {
    let mut r = make_cron_resource("old");
    r.state = Some("absent".to_string());
    r.owner = None;
    let script = apply_script(&r);
    assert!(script.contains("FJ_M='# forjar:old'"), "{script}");
    assert!(script.contains("crontab -u 'root' -"));
    assert!(!script.contains("echo '"));
}

#[test]
fn test_fj153_cron_custom_user() {
    let mut r = make_cron_resource("deploy-sync");
    r.owner = Some("deploy".to_string());
    r.schedule = Some("*/5 * * * *".to_string());
    r.command = Some("/opt/sync.sh".to_string());
    let script = apply_script(&r);
    assert!(script.contains("crontab -u 'deploy'"));
    assert!(script.contains("*/5 * * * *"));
    assert!(script.contains("forjar:deploy-sync"));
}

#[test]
fn test_fj036_cron_state_query_lists_crontab() {
    let r = make_cron_resource("hourly-sync");
    let script = state_query_script(&r);
    assert!(
        script.contains("LC_ALL=C $SUDO crontab -u 'root' -l"),
        "state_query must use 'crontab -l' to list entries, under sudo"
    );
    assert!(
        script.contains("forjar:hourly-sync"),
        "state_query must filter by forjar tag"
    );
}

/// #1427: a removed cron job (state absent, marker not in the crontab) passes check.
#[test]
fn cron_check_absent_is_converged_without_marker() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path();
    for (name, body) in [("id", "echo 0"), ("crontab", "exit 0")] {
        let p = bin.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut r = make_cron_resource("backup");
    r.state = Some("absent".to_string());
    let script = check_script(&r);
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let status = std::process::Command::new("sh")
        .arg("-c")
        .arg(&script)
        .env("PATH", path)
        .status()
        .unwrap();
    assert!(
        status.success(),
        "absent job with no marker must pass check"
    );
}
