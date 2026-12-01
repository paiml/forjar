//! FJ-033 / forjar#348: cron resource handler tests.
//!
//! Split out of cron.rs, which was exactly at the 500-line limit.
//! Asserts on generated script text only; never spawns a shell or crontab.
//!
//! forjar#362: the removal assertions here used to pin `grep -v '# forjar:x'`
//! with messages like "must remove old entry before re-adding" and
//! "(prevents duplication)". That filter dropped only the two COMMENT lines —
//! the job itself survived and was duplicated — so the assertions were pinning
//! text, not behaviour, and they are the reason the defect shipped. Removal is
//! now proved by executing the script against a fake crontab in
//! `tests_cron_exec.rs`; what stays here is only that the block markers reach
//! the deletion filter as exact, correctly-escaped words.

use super::cron::*;
use crate::core::types::{MachineTarget, Resource, ResourceType};

fn make_cron_resource(name: &str) -> Resource {
    Resource {
        phony: false,
        resource_type: ResourceType::Cron,
        machine: MachineTarget::Single("m1".to_string()),
        state: None,
        depends_on: vec![],
        provider: None,
        packages: vec![],
        version: None,
        path: None,
        content: None,
        source: None,
        target: None,
        owner: Some("root".to_string()),
        group: None,
        mode: None,
        name: Some(name.to_string()),
        enabled: None,
        restart_on: vec![],
        triggers: vec![],
        fs_type: None,
        options: None,
        uid: None,
        shell: None,
        home: None,
        groups: vec![],
        ssh_authorized_keys: vec![],
        system_user: false,
        schedule: Some("0 * * * *".to_string()),
        command: Some("/usr/local/bin/backup.sh".to_string()),
        image: None,
        ports: vec![],
        environment: vec![],
        volumes: vec![],
        restart: None,
        network: None,
        protocol: None,
        port: None,
        action: None,
        from_addr: None,
        recipe: None,
        inputs: std::collections::HashMap::new(),
        arch: vec![],
        tags: vec![],
        resource_group: None,
        when: None,
        count: None,
        for_each: None,
        chroot_dir: None,
        namespace_uid: None,
        namespace_gid: None,
        seccomp: false,
        netns: false,
        cpuset: None,
        memory_limit: None,
        overlay_lower: None,
        overlay_upper: None,
        overlay_work: None,
        overlay_merged: None,
        format: None,
        quantization: None,
        checksum: None,
        cache_dir: None,
        gpu_backend: None,
        driver_version: None,
        cuda_version: None,
        rocm_version: None,
        devices: vec![],
        persistence_mode: None,
        compute_mode: None,
        gpu_memory_limit_mb: None,
        output_artifacts: vec![],
        completion_check: None,
        timeout: None,
        working_dir: None,
        task_mode: None,
        task_inputs: vec![],
        stages: vec![],
        cache: false,
        gpu_device: None,
        restart_delay: None,
        quality_gate: None,
        health_check: None,
        restart_policy: None,
        pre_apply: None,
        post_apply: None,
        lifecycle: None,
        store: false,
        sudo: false,
        script: None,
        gather: vec![],
        scatter: vec![],
        build_machine: None,
        repo: None,
        tag: None,
        asset_pattern: None,
        binary: None,
        install_dir: None,
        overlay_ip: None,
        overlay_iface: None,
        overlay_hosts: None,
        overlay_firewall: None,
        ..Default::default()
    }
}

#[test]
fn test_fj033_check_cron() {
    let r = make_cron_resource("backup");
    let script = check_script(&r);
    // forjar#348: the READ is as privileged as the write.
    assert!(
        script.contains("LC_ALL=C $SUDO crontab -u 'root' -l"),
        "{script}"
    );
    assert!(script.contains("forjar:backup"));
    assert!(script.contains("exists:backup"));
    assert!(script.contains("missing:backup"));
}

#[test]
fn test_fj033_apply_present() {
    let r = make_cron_resource("backup");
    let script = apply_script(&r);
    assert!(script.contains("set -euo pipefail"));
    assert!(script.contains("crontab -u 'root'"));
    assert!(script.contains("0 * * * *"));
    assert!(script.contains("/usr/local/bin/backup.sh"));
    assert!(script.contains("# forjar:backup"));
}

#[test]
fn test_fj033_apply_absent() {
    let mut r = make_cron_resource("old-job");
    r.state = Some("absent".to_string());
    let script = apply_script(&r);
    assert!(script.contains("FJ_M='# forjar:old-job'"), "{script}");
}

#[test]
fn test_fj033_state_query() {
    let r = make_cron_resource("backup");
    let script = state_query_script(&r);
    assert!(
        script.contains("LC_ALL=C $SUDO crontab -u 'root' -l"),
        "{script}"
    );
    assert!(script.contains("forjar:backup"));
    assert!(script.contains("cron=MISSING:backup"));
}

#[test]
fn test_fj033_custom_user() {
    let mut r = make_cron_resource("deploy-sync");
    r.owner = Some("deploy".to_string());
    let script = apply_script(&r);
    assert!(script.contains("crontab -u 'deploy'"));
}

#[test]
fn test_fj033_sudo_detection() {
    let r = make_cron_resource("job");
    let script = apply_script(&r);
    assert!(script.contains("SUDO=\"\""));
    assert!(script.contains("$SUDO crontab"));
}

/// Verify tagging prevents cron entry collisions.
#[test]
fn test_fj033_unique_tagging() {
    let r1 = make_cron_resource("job-a");
    let r2 = make_cron_resource("job-b");
    let s1 = apply_script(&r1);
    let s2 = apply_script(&r2);
    assert!(s1.contains("# forjar:job-a"));
    assert!(s2.contains("# forjar:job-b"));
    assert!(!s1.contains("# forjar:job-b"));
}

#[test]
fn test_fj033_apply_preserves_existing_entries() {
    // The old entry must reach the deletion filter before the fresh block is
    // appended. That it is ACTUALLY removed — and that unrelated lines are not
    // — is proved by executing the script:
    // tests_cron_exec::fj362_three_applies_install_one_job.
    let r = make_cron_resource("backup");
    let script = apply_script(&r);
    assert!(script.contains("FJ_M='# forjar:backup'"), "{script}");
    assert!(script.contains("FJ_C='# forjar-cmd:backup'"), "{script}");
}

#[test]
fn test_fj033_absent_preserves_other_entries() {
    // Absent should only remove the matching forjar entry
    let mut r = make_cron_resource("old-job");
    r.state = Some("absent".to_string());
    let script = apply_script(&r);
    assert!(script.contains("FJ_M='# forjar:old-job'"), "{script}");
    assert!(script.contains("FJ_C='# forjar-cmd:old-job'"), "{script}");
    // Should re-install the filtered crontab
    assert!(script.contains("crontab -u 'root' -"));
}

#[test]
fn test_fj033_default_schedule_and_command() {
    let mut r = make_cron_resource("defaults");
    r.schedule = None;
    r.command = None;
    let script = apply_script(&r);
    assert!(
        script.contains("* * * * *"),
        "default schedule should be every minute"
    );
    assert!(script.contains("true"), "default command should be 'true'");
}

#[test]
fn test_fj033_check_custom_user() {
    let mut r = make_cron_resource("sync");
    r.owner = Some("www-data".to_string());
    let script = check_script(&r);
    assert!(
        script.contains("LC_ALL=C $SUDO crontab -u 'www-data' -l"),
        "{script}"
    );
}

#[test]
fn test_fj033_state_query_custom_user() {
    let mut r = make_cron_resource("sync");
    r.owner = Some("deploy".to_string());
    let script = state_query_script(&r);
    assert!(
        script.contains("LC_ALL=C $SUDO crontab -u 'deploy' -l"),
        "{script}"
    );
}

// ── Edge-case tests (FJ-123) ─────────────────────────────────

#[test]
fn test_fj033_no_name_defaults_to_unknown() {
    let mut r = make_cron_resource("placeholder");
    r.name = None;
    let check = check_script(&r);
    assert!(check.contains("forjar:unknown"));
    let apply = apply_script(&r);
    assert!(apply.contains("# forjar:unknown"));
    let query = state_query_script(&r);
    assert!(query.contains("forjar:unknown"));
}

#[test]
fn test_fj033_no_owner_defaults_to_root() {
    let mut r = make_cron_resource("job");
    r.owner = None;
    let script = apply_script(&r);
    assert!(script.contains("crontab -u 'root'"));
}

#[test]
fn test_fj033_absent_ignores_schedule_and_command() {
    // In absent state, schedule/command are irrelevant — script should only grep -v
    let mut r = make_cron_resource("old-job");
    r.state = Some("absent".to_string());
    r.schedule = Some("0 3 * * *".to_string());
    r.command = Some("/bin/cleanup".to_string());
    let script = apply_script(&r);
    assert!(
        !script.contains("0 3 * * *"),
        "absent should not include schedule"
    );
    assert!(
        !script.contains("/bin/cleanup"),
        "absent should not include command"
    );
    assert!(script.contains("FJ_M='# forjar:old-job'"), "{script}");
}

#[test]
fn test_fj033_apply_cmd_tag_idempotency() {
    // The cmd tag is both written and given to the deletion filter, so a
    // re-apply replaces the block rather than stacking a second one. The
    // "prevents duplication" this test used to claim is asserted for real in
    // tests_cron_exec::fj362_three_applies_install_one_job.
    let r = make_cron_resource("backup");
    let script = apply_script(&r);
    assert!(script.contains("FJ_C='# forjar-cmd:backup'"), "{script}");
    assert!(script.contains("echo '# forjar-cmd:backup'"));
}

// ── FJ-132: Additional cron edge case tests ─────────────────

#[test]
fn test_fj132_check_script_default_name() {
    let mut r = make_cron_resource("placeholder");
    r.name = None;
    let script = check_script(&r);
    assert!(script.contains("forjar:unknown"));
}

#[test]
fn test_fj132_state_query_default_owner() {
    let mut r = make_cron_resource("job");
    r.owner = None;
    let script = state_query_script(&r);
    assert!(
        script.contains("LC_ALL=C $SUDO crontab -u 'root' -l"),
        "{script}"
    );
}

#[test]
fn test_fj132_apply_special_chars_in_command() {
    let mut r = make_cron_resource("log-rotate");
    r.command = Some("/usr/sbin/logrotate /etc/logrotate.d/*.conf".to_string());
    let script = apply_script(&r);
    assert!(script.contains("/usr/sbin/logrotate /etc/logrotate.d/*.conf"));
}

#[test]
fn test_fj132_apply_five_field_schedule() {
    let mut r = make_cron_resource("weekly");
    r.schedule = Some("0 3 * * 0".to_string());
    let script = apply_script(&r);
    assert!(script.contains("0 3 * * 0"));
}

#[test]
fn test_fj132_check_and_query_same_user() {
    // check_script and state_query_script should use the same user
    let mut r = make_cron_resource("sync");
    r.owner = Some("www-data".to_string());
    let check = check_script(&r);
    let query = state_query_script(&r);
    let apply = apply_script(&r);
    // forjar#348: one resolution, three call sites — the same user AND the
    // same privilege. They used to decide independently, which is how the
    // apply could write root's crontab while the check read the SSH user's.
    assert!(
        check.contains("LC_ALL=C $SUDO crontab -u 'www-data'"),
        "{check}"
    );
    assert!(
        query.contains("LC_ALL=C $SUDO crontab -u 'www-data'"),
        "{query}"
    );
    assert!(
        apply.contains("LC_ALL=C $SUDO crontab -u 'www-data'"),
        "{apply}"
    );
}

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
