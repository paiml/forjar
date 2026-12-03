use super::docker::*;
use super::tests_docker_b::make_docker_resource;
use crate::core::types::Resource;

/// Run the generated script for `state` on container `name` with a fake `docker` on PATH.
/// Runs under bash: the generated scripts use `set -o pipefail`, which dash rejects.
/// Returns (exit 0?, stdout and stderr together).
fn run_named(
    name: &str,
    state: &str,
    fake_docker_body: &str,
    script: fn(&Resource) -> String,
) -> (bool, String) {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("docker");
    std::fs::write(&p, format!("#!/bin/sh\n{fake_docker_body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut r = make_docker_resource(name, "nginx:1");
    r.state = Some(state.to_string());
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = std::process::Command::new("bash")
        .arg("-c")
        .arg(script(&r))
        .env("PATH", path)
        .output()
        .unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

/// Run `run_named` for container `web`.
fn run_with_fake_docker(
    state: &str,
    fake_docker_body: &str,
    script: fn(&Resource) -> String,
) -> (bool, String) {
    run_named("web", state, fake_docker_body, script)
}

/// Run a check script with a fake `docker` on PATH; true when it exits 0.
fn docker_check_passes(state: &str, fake_docker_body: &str) -> bool {
    run_with_fake_docker(state, fake_docker_body, check_script).0
}

/// Run the apply script with a fake `docker` on PATH; true when it exits 0.
fn docker_apply_succeeds(state: &str, fake_docker_body: &str) -> bool {
    run_with_fake_docker(state, fake_docker_body, apply_script).0
}

/// #1426 / forjar#1538: absent passes only when docker answered and lists no such container.
#[test]
fn docker_check_absent_passes_when_docker_answers_with_nothing() {
    assert!(docker_check_passes("absent", "exit 0"));
}

/// A daemon error is not an absent container: every docker call failing must fail the check.
#[test]
fn docker_check_absent_fails_when_docker_errors_on_every_call() {
    assert!(!docker_check_passes("absent", "exit 1"));
}

/// A listed container is present, so absent fails.
#[test]
fn docker_check_absent_fails_when_container_is_listed() {
    assert!(!docker_check_passes("absent", "echo web"));
}

/// A missing container is not stopped: the check fails and its words never say running.
#[test]
fn docker_check_stopped_fails_on_missing_container_not_running() {
    let body = "case \"$1\" in inspect) exit 1;; esac";
    let (ok, out) = run_with_fake_docker("stopped", body, check_script);
    assert!(!ok, "missing container must not be stopped: {out}");
    assert!(
        out.contains("missing:web"),
        "must name the missing container: {out}"
    );
    assert!(!out.contains("running:"), "must not say running: {out}");
}

/// #1426: state stopped is converged when .State.Running is false.
#[test]
fn docker_check_stopped_passes_on_false() {
    let body = "case \"$1\" in ps) echo web;; inspect) echo false;; esac";
    assert!(docker_check_passes("stopped", body));
}

/// Apply for stopped on a missing container fails clearly instead of reporting success.
#[test]
fn docker_apply_stopped_missing_container_exits_nonzero() {
    assert!(!docker_apply_succeeds("stopped", "exit 0"));
}

/// Apply for stopped on a container that exists succeeds, including when already stopped.
#[test]
fn docker_apply_stopped_existing_container_succeeds() {
    let body = "case \"$1\" in ps) echo web;; stop) exit 0;; esac";
    assert!(docker_apply_succeeds("stopped", body));
}

/// A daemon error on the apply path is a failure, not a silent success.
#[test]
fn docker_apply_stopped_daemon_error_exits_nonzero() {
    assert!(!docker_apply_succeeds("stopped", "exit 1"));
}

/// Dotted names are regex-filtered by docker, so `web.1` also lists `webx1`.
/// Matching is by whole line: a listing that holds `web.1` means the container exists.
#[test]
fn docker_check_absent_fails_when_name_is_among_prefix_matches() {
    let (ok, out) = run_named("web.1", "absent", "echo web.1; echo webx1", check_script);
    assert!(!ok, "web.1 exists, absent must fail: {out}");
    assert!(out.contains("present:web.1"), "must say present: {out}");
}

/// The stopped check finds `web.1` among `webx1` and reads its running state.
#[test]
fn docker_check_stopped_finds_name_among_prefix_matches() {
    let body = "case \"$1\" in ps) printf 'web.1\\nwebx1\\n';; inspect) echo false;; esac";
    let (ok, out) = run_named("web.1", "stopped", body, check_script);
    assert!(ok, "web.1 is stopped, check must pass: {out}");
}

/// Apply for stopped finds `web.1` among `webx1` and stops it instead of failing.
#[test]
fn docker_apply_stopped_finds_name_among_prefix_matches() {
    let body = "case \"$1\" in ps) printf 'web.1\\nwebx1\\n';; stop) exit 0;; esac";
    let (ok, out) = run_named("web.1", "stopped", body, apply_script);
    assert!(ok, "web.1 exists, apply must succeed: {out}");
    assert!(
        !out.contains("no such container"),
        "must not report missing: {out}"
    );
}

/// Only `webx1` is listed for `web.1`: absent passes, because no line is `web.1`.
#[test]
fn docker_check_absent_passes_when_only_prefix_match_is_listed() {
    let (ok, out) = run_named("web.1", "absent", "echo webx1", check_script);
    assert!(ok, "no web.1 is listed, absent must pass: {out}");
}

/// Only `webx1` is listed for `web.1`: stopped says missing, never running.
#[test]
fn docker_check_stopped_reports_missing_when_only_prefix_match_is_listed() {
    let body = "case \"$1\" in ps) echo webx1;; inspect) echo false;; esac";
    let (ok, out) = run_named("web.1", "stopped", body, check_script);
    assert!(!ok, "web.1 is missing, stopped must fail: {out}");
    assert!(out.contains("missing:web.1"), "must say missing: {out}");
}

/// forjar#1538: absent apply is unchanged. Stop and rm are both tolerated, so a
/// missing container is removed quietly; the absent check still fails closed on a
/// daemon error or a listed container (see the docker_check_absent_* rows above).
#[test]
fn docker_apply_absent_stop_and_rm_are_tolerated() {
    let mut r = make_docker_resource("gone", "nginx:1");
    r.state = Some("absent".to_string());
    let script = apply_script(&r);
    assert!(
        script.contains("docker stop 'gone' 2>/dev/null || true"),
        "{script}"
    );
    assert!(
        script.contains("docker rm 'gone' 2>/dev/null || true"),
        "{script}"
    );
}
