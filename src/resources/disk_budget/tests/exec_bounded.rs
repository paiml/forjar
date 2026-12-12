//! FS-0992: the pass deadline, bounded walks and the no-timeout exit.

use super::execution::{mk_target, run_env, script_for};
use super::*;
use std::os::unix::fs::PermissionsExt;

/// Write an executable `tool` shim with `body` into `dir`; returns `dir`.
fn shim(dir: &std::path::Path, tool: &str, body: &str) -> std::path::PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join(tool);
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir.to_path_buf()
}

/// Write the reaper for a cargo-target rule over `root`; returns the script path.
fn reaper(tmp: &std::path::Path, root: &std::path::Path, kind: ReclaimKind) -> std::path::PathBuf {
    let script = tmp.join("reaper.sh");
    std::fs::write(&script, script_for(&root.to_string_lossy(), kind)).unwrap();
    script
}

/// FS-0992: a pass whose deadline has already passed deletes nothing and says so.
/// The df stub makes the target reachable, so without the deadline it WOULD go.
#[test]
fn a_pass_past_its_deadline_deletes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let dead = mk_target(&root, "dead");
    let script = reaper(tmp.path(), &root, ReclaimKind::CargoTarget);
    let env = [("FORJAR_BUDGET_PASS_SECS", "0")];
    let path = std::env::var("PATH").unwrap();
    let log = run_env(&script, &tmp.path().join("status.json"), &path, &env);
    assert!(log.contains("NOT MEASURED"), "{log}");
    assert!(
        dead.exists(),
        "a pass past its deadline must delete nothing: {log}"
    );
}

/// FS-0992 item 2: with no timeout(1) on PATH the pass stops before any rule runs.
/// Nothing is deleted and the log names the missing binary.
#[test]
fn without_timeout_on_path_no_walk_runs_and_nothing_is_deleted() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let dead = mk_target(&root, "dead");
    let script = reaper(tmp.path(), &root, ReclaimKind::CargoTarget);
    // Every system binary except timeout(1).
    let bare = tmp.path().join("bare-bin");
    std::fs::create_dir_all(&bare).unwrap();
    for sys in ["/usr/bin", "/bin"] {
        for e in std::fs::read_dir(sys).into_iter().flatten().flatten() {
            if e.file_name() != "timeout" {
                let _ = std::os::unix::fs::symlink(e.path(), bare.join(e.file_name()));
            }
        }
    }
    assert!(
        !bare.join("timeout").exists(),
        "precondition: no timeout on PATH"
    );
    let status = tmp.path().join("status.json");
    let log = run_env(&script, &status, &bare.to_string_lossy(), &[]);
    assert!(
        dead.exists(),
        "no timeout(1): nothing may be deleted: {log}"
    );
    assert!(
        log.contains("timeout"),
        "the log must name timeout(1): {log}"
    );
}

/// FS-0992: a find that outlives the pass deadline is killed at the deadline. The
/// cargo walk and the TTL walk both report NOT MEASURED and delete nothing. The
/// shim's marker is written only if it runs to completion.
#[test]
fn every_bounded_walk_returns_by_the_pass_deadline_with_not_measured() {
    for kind in [ReclaimKind::CargoTarget, ReclaimKind::TtlTree] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("src");
        let dead = mk_target(&root, "dead");
        let script = reaper(tmp.path(), &root, kind);
        let mark = tmp.path().join("finished");
        let body = format!("sleep 15\ntouch '{}'\nexit 0", mark.display());
        let slow = shim(&tmp.path().join("slow"), "find", &body);
        let path = format!("{}:{}", slow.display(), std::env::var("PATH").unwrap());
        let started = std::time::Instant::now();
        let env = [("FORJAR_BUDGET_PASS_SECS", "2")];
        let log = run_env(&script, &tmp.path().join("status.json"), &path, &env);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "{kind:?}: {log}"
        );
        assert!(
            !mark.exists(),
            "{kind:?}: the slow find was not killed: {log}"
        );
        assert!(log.contains("NOT MEASURED"), "{kind:?}: {log}");
        assert!(
            dead.exists(),
            "{kind:?}: a walk past its deadline must delete nothing"
        );
    }
}

/// Run `body` under `sh` right after the reaper's shared prelude, so one helper is
/// probed on its own. Returns the exit code and the combined output.
fn probe(body: &str, env: &[(&str, &str)]) -> (i32, String) {
    let script = format!("{}\n{body}\n", super::super::detect::prelude());
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(&script)
        .envs(env.iter().copied())
        .output()
        .expect("sh");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code().unwrap_or(-1), text)
}

/// A zero, leading-zero, non-numeric or 10+ digit find timeout falls back to the
/// default; `timeout 0` would mean no limit at all.
#[test]
fn a_zero_or_oversized_find_timeout_falls_back_to_the_default() {
    for v in ["0", "00", "007", "-5", "abc", "12345678901234567890"] {
        let (_, out) = probe(
            "echo \"$FB_FIND_TIMEOUT\"",
            &[("FORJAR_BUDGET_FIND_TIMEOUT", v)],
        );
        assert_eq!(out.trim(), "120", "FIND_TIMEOUT={v}");
    }
    let (_, out) = probe(
        "echo \"$FB_FIND_TIMEOUT\"",
        &[("FORJAR_BUDGET_FIND_TIMEOUT", "30")],
    );
    assert_eq!(out.trim(), "30", "a valid timeout is kept");
}

/// A clock read that is not plain digits counts as pass over, so no walk or delete
/// starts. Before the guard, `[ "" -ge N ]` returned 2, which read as "not over".
#[test]
fn pass_over_treats_an_unreadable_clock_as_over() {
    let (rc, out) = probe(
        "FB_DEADLINE=1500\n\
         fb_now() { printf ''; }; fb_pass_over && echo OVER || echo UNDER\n\
         fb_now() { echo abc; }; fb_pass_over && echo OVER || echo UNDER\n\
         fb_now() { echo 12345678901; }; fb_pass_over && echo OVER || echo UNDER\n\
         fb_now() { echo 1000; }; fb_pass_over && echo OVER || echo UNDER\n\
         fb_now() { echo 2000; }; fb_pass_over && echo OVER || echo UNDER",
        &[],
    );
    assert_eq!(rc, 0, "{out}");
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        ["OVER", "OVER", "OVER", "UNDER", "OVER"]
    );
}

/// With an unreadable clock every bounded walk answers 124 (NOT MEASURED) and the
/// shell keeps running. Before the guard, `$(( ))` on an empty read was a syntax
/// error that killed the shell.
#[test]
fn a_bounded_walk_with_an_unreadable_clock_answers_124() {
    let (rc, out) = probe(
        "FB_DEADLINE=1500; fb_now() { printf ''; }; fb_bounded true; echo \"rc=$?\"",
        &[],
    );
    assert_eq!(rc, 0, "{out}");
    assert!(out.contains("rc=124"), "{out}");
}

/// A clock that cannot be read when the deadline is set ends the pass NOT MEASURED
/// before any rule runs, and nothing is deleted.
#[test]
fn an_unreadable_clock_at_pass_start_is_not_measured_and_deletes_nothing() {
    let Some(real_awk) = ["/usr/bin/awk", "/bin/awk"]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists())
    else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let dead = mk_target(&root, "dead");
    let script = reaper(tmp.path(), &root, ReclaimKind::CargoTarget);
    // awk answers nothing for /proc/uptime; every other awk call passes through.
    let body = format!("case \"$*\" in *uptime*) exit 0 ;; esac\nexec {real_awk} \"$@\"");
    let awk = shim(&tmp.path().join("awk-shim"), "awk", &body);
    let path = format!("{}:{}", awk.display(), std::env::var("PATH").unwrap());
    let log = run_env(&script, &tmp.path().join("status.json"), &path, &[]);
    assert!(log.contains("NOT MEASURED"), "{log}");
    assert!(
        !log.contains("start:"),
        "no rule may run without a clock: {log}"
    );
    assert!(
        dead.exists(),
        "an unreadable clock must delete nothing: {log}"
    );
}

/// A pass-seconds value of 10+ digits cannot overflow `$(( ))`; it falls back to the
/// default deadline, so the pass still reclaims.
#[test]
fn an_oversized_pass_seconds_falls_back_to_the_default_deadline() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let dead = mk_target(&root, "dead");
    let script = reaper(tmp.path(), &root, ReclaimKind::CargoTarget);
    let env = [("FORJAR_BUDGET_PASS_SECS", "12345678901234567890")];
    let path = std::env::var("PATH").unwrap();
    let log = run_env(&script, &tmp.path().join("status.json"), &path, &env);
    assert!(
        log.contains("reclaimed"),
        "the default deadline must apply: {log}"
    );
    assert!(
        !dead.exists(),
        "the default deadline must let the pass reclaim: {log}"
    );
}
