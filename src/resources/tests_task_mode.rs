//! Task mode, PID and ldd script tests, split from tests_task.rs to stay under the 500-line limit.

use super::task::*;
use super::tests_task::make_task_resource;
use crate::core::types::TaskMode;

// ── FJ-2700/E21: Mode-aware script tests ──

#[test]
fn test_service_mode_apply_script() {
    let mut r = make_task_resource("apr serve --port 8080");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("inference".into());
    let script = apply_script(&r);
    assert!(script.contains("nohup"), "service must background");
    assert!(script.contains("forjar-svc-inference.pid"), "PID file");
    assert!(script.contains("already running"), "idempotent check");
    assert!(script.contains("FORJAR_SVC_PID"));
}

#[test]
fn test_service_mode_with_health_check() {
    let mut r = make_task_resource("python server.py");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("api".into());
    r.health_check = Some(crate::core::types::HealthCheck {
        command: "curl -sf http://localhost:8080/health".into(),
        timeout: Some("5s".into()),
        retries: Some(3),
        ..Default::default()
    });
    let script = apply_script(&r);
    assert!(script.contains("curl -sf"), "health check command");
    assert!(script.contains("seq 1 3"), "retry loop");
    assert!(script.contains("healthy"), "health status output");
}

#[test]
fn test_service_mode_check_script() {
    let mut r = make_task_resource("server");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("web".into());
    let script = check_script(&r);
    assert!(script.contains("forjar-svc-web.pid"), "PID file check");
    assert!(script.contains("kill -0"), "process liveness check");
}

#[test]
fn test_dispatch_mode_apply_script() {
    let mut r = make_task_resource("deploy.sh v1.0");
    r.task_mode = Some(TaskMode::Dispatch);
    let script = apply_script(&r);
    assert!(script.contains("deploy.sh v1.0"));
    assert!(!script.contains("DISPATCH BLOCKED"));
}

#[test]
fn test_dispatch_mode_with_gate() {
    use crate::core::types::QualityGate;
    let mut r = make_task_resource("deploy.sh v1.0");
    r.task_mode = Some(TaskMode::Dispatch);
    r.quality_gate = Some(QualityGate {
        command: Some("test -f /ready.flag".into()),
        message: Some("Not ready for deploy".into()),
        ..Default::default()
    });
    let script = apply_script(&r);
    assert!(script.contains("test -f /ready.flag"), "gate command");
    assert!(
        script.contains("DISPATCH BLOCKED: Not ready for deploy"),
        "gate failure message"
    );
    assert!(script.contains("deploy.sh v1.0"), "dispatch command");
    let gate_pos = script.find("DISPATCH BLOCKED").unwrap();
    let cmd_pos = script.find("deploy.sh v1.0").unwrap();
    assert!(gate_pos < cmd_pos, "gate must run before dispatch");
}

#[test]
fn test_batch_mode_explicit() {
    let mut r = make_task_resource("cargo build");
    r.task_mode = Some(TaskMode::Batch);
    let script = apply_script(&r);
    assert!(script.contains("set -euo pipefail"));
    assert!(script.contains("cargo build"));
    assert!(!script.contains("nohup"));
    assert!(!script.contains("DISPATCH BLOCKED"));
}

#[test]
fn test_service_mode_with_working_dir() {
    let mut r = make_task_resource("./start.sh");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("app".into());
    r.working_dir = Some("/opt/app".into());
    let script = apply_script(&r);
    assert!(script.contains("cd '/opt/app'"));
    assert!(script.contains("nohup"));
}

// ── FJ-3000: PID-aware health check ──

#[test]
fn test_fj3000_service_health_check_pid_liveness() {
    let mut r = make_task_resource("python server.py");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("api".into());
    r.health_check = Some(crate::core::types::HealthCheck {
        command: "curl -sf http://localhost:8080/health".into(),
        timeout: Some("10s".into()),
        retries: Some(5),
        ..Default::default()
    });
    let script = apply_script(&r);
    // Must check PID liveness before each health probe
    assert!(
        script.contains("kill -0 \"$FORJAR_SVC_PID\""),
        "health loop must check PID liveness"
    );
    // Must tail log on PID death for debugging
    assert!(script.contains("tail -20"), "must tail log when PID dies");
    // Must clean up PID file on death
    assert!(script.contains("rm -f"), "must clean up PID file on death");
    // Must exit 1 on PID death
    assert!(
        script.contains("DIED during startup"),
        "must report PID death"
    );
}

#[test]
fn test_fj3000_service_no_health_check_no_pid_loop() {
    let mut r = make_task_resource("./daemon");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("daemon".into());
    // No health_check configured
    let script = apply_script(&r);
    // Should NOT have a health check loop at all
    assert!(
        !script.contains("seq 1"),
        "no retry loop without health check"
    );
    // But must still have PID capture
    assert!(script.contains("FORJAR_SVC_PID=$!"));
}

#[test]
fn test_fj3000_pid_check_before_health_probe() {
    let mut r = make_task_resource("./start");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("svc".into());
    r.health_check = Some(crate::core::types::HealthCheck {
        command: "test -f /ready".into(),
        timeout: Some("3s".into()),
        retries: Some(2),
        ..Default::default()
    });
    let script = apply_script(&r);
    // PID liveness check must come BEFORE health probe in the loop
    let pid_check_pos = script.find("kill -0 \"$FORJAR_SVC_PID\"").unwrap();
    let health_probe_pos = script.find("test -f /ready").unwrap();
    assert!(
        pid_check_pos < health_probe_pos,
        "PID check must precede health probe"
    );
}

// ── FJ-3030: ldd check injection ──

#[test]
fn test_fj3030_service_check_ldd_absolute_path() {
    let mut r = make_task_resource("/opt/llama/llama-server --port 8080");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("llama".into());
    let script = check_script(&r);
    assert!(
        script.contains("ldd"),
        "service check for absolute binary must inject ldd"
    );
    assert!(
        script.contains("/opt/llama/llama-server"),
        "must check the actual binary"
    );
    assert!(script.contains("not found"), "must grep for missing .so");
    assert!(script.contains("ldd-fail"), "must report ldd failure");
}

#[test]
fn test_fj3030_service_check_no_ldd_relative_cmd() {
    let mut r = make_task_resource("python server.py");
    r.task_mode = Some(TaskMode::Service);
    r.name = Some("api".into());
    let script = check_script(&r);
    assert!(!script.contains("ldd"), "relative commands skip ldd check");
}

#[test]
fn test_fj3030_extract_absolute_binary() {
    assert_eq!(
        extract_absolute_binary("/usr/bin/nginx"),
        Some("/usr/bin/nginx")
    );
    assert_eq!(
        extract_absolute_binary("nohup /opt/bin/srv"),
        Some("/opt/bin/srv")
    );
    assert_eq!(
        extract_absolute_binary("LD_LIBRARY_PATH=/opt/lib nohup /opt/bin/srv"),
        Some("/opt/bin/srv")
    );
    assert_eq!(extract_absolute_binary("python server.py"), None);
    assert_eq!(extract_absolute_binary("echo hello"), None);
}

/// A `completion_check` written as a YAML FOLDED scalar (`>-`) arrives already
/// collapsed onto ONE line. The apply wrapper used to inline it into
/// `if ! { <check> ; }; then`, putting forjar's `if`/`then` on the same physical
/// line as the check's `do`/`done`, which bashrs' line-based SC2135/SC2136 read
/// as a malformed `if`. Both are SC2*, which `validate_script` does not filter,
/// and both are Error severity — so `forjar apply` aborted the resource as an I8
/// violation over a check containing no `if` at all.
///
/// Same defect as #281 in verdict.rs, at a generator that fix missed. Found by
/// applying the gx10 `cpu-eco-enable` task, whose check loops over cpufreq
/// policies: the script and unit deployed and the enable failed I8.
#[test]
fn a_folded_completion_check_with_a_loop_does_not_collide_with_if_then() {
    let mut r = make_task_resource("enable cpu-eco");
    r.completion_check = Some(
        "sh -c 'systemctl is-enabled cpu-eco.service >/dev/null 2>&1 || exit 1; \
for p in /sys/devices/system/cpu/cpufreq/policy*/scaling_governor; do \
[ \"$(cat \"$p\")\" = schedutil ] || exit 1; done; exit 0'"
            .to_string(),
    );
    let script = apply_script(&r);

    // No line may carry both forjar's `if` and the check's `do` — that is the
    // collision SC2136 detects.
    for line in script.lines() {
        assert!(
            !(line.contains("if ") && line.contains("; do")),
            "forjar put its `if` on the same line as the check's `do`:\n{line}"
        );
    }

    // And the emitted script must survive forjar's own I8 gate.
    if let Err(e) = crate::core::purifier::validate_script(&script) {
        panic!("task apply_script fails forjar's own I8 gate:\n{script}\n\n{e}");
    }
}
