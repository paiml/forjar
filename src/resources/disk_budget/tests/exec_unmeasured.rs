//! Byte-budget fail-closed: a `df -P -k` figure that is not an integer is NOT
//! MEASURED: nothing is deleted, the pass exits non-zero, the heartbeat says so.

use super::execution::mk_target;
use super::*;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

/// Write a `df` stub running `body` and return its directory, to put first on PATH.
fn df_stub(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
    let dfdir = dir.join("dfstub");
    std::fs::create_dir_all(&dfdir).unwrap();
    let df = dfdir.join("df");
    std::fs::write(&df, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&df, std::fs::Permissions::from_mode(0o755)).unwrap();
    dfdir
}

/// Generate the reaper with one cargo-target rule per (name, root), 85% trigger.
fn script_over(dir: &std::path::Path, roots: &[(&str, &std::path::Path)]) -> std::path::PathBuf {
    let mut r = res();
    r.budget.reclaim = roots
        .iter()
        .map(|(name, root)| ReclaimRule {
            name: (*name).into(),
            roots: vec![root.to_string_lossy().into_owned()],
            kind: ReclaimKind::CargoTarget,
            min_idle_minutes: 1,
            max_age: None,
            idle_days: None,
        })
        .collect();
    r.budget.high_watermark_pct = Some(85);
    r.budget.target_free_pct = Some(20);
    let script = dir.join("reaper.sh");
    std::fs::write(&script, reaper_script(&r).expect("script")).unwrap();
    script
}

/// Run the reaper with `dfdir` first on PATH: (combined log, exit ok, heartbeat JSON).
fn run_reaper(
    script: &std::path::Path,
    dfdir: &std::path::Path,
) -> (String, bool, serde_json::Value) {
    let status = script.with_extension("status.json");
    let path = format!("{}:{}", dfdir.display(), std::env::var("PATH").unwrap());
    let out = Command::new("sh")
        .arg(script)
        .env("PATH", &path)
        .env("FORJAR_BUDGET_EXECUTE", "1")
        .env("FORJAR_BUDGET_STATUS", &status)
        .output()
        .expect("run reaper");
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = std::fs::read_to_string(&status).expect("heartbeat written");
    let json = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("heartbeat is not JSON ({e}): {text}"));
    (log, out.status.success(), json)
}

const HEADER: &str = "echo 'Filesystem 1024-blocks Used Available Capacity Mounted on'";

/// The FIRST read is unmeasured (`-` as Use%) and every later read is valid
/// (10%). No rule runs, so the pass must still fail: it is not "met", whatever the
/// final read says. Red before the fix, where the final read set target_met 1.
#[test]
fn a_first_read_unmeasured_then_valid_is_not_reported_met() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let dead = mk_target(&root, "dead");
    let script = script_over(tmp.path(), &[("fixture", &root)]);
    // Read 1 (start) is `-`; every read after it is 10%.
    let count = tmp.path().join("df-count");
    let body = format!(
        "{HEADER}\nn=$(cat '{c}' 2>/dev/null || echo 0); n=$((n+1)); echo $n > '{c}'; \
         if [ \"$n\" -eq 1 ]; then echo '/dev/stub 4096 409 3687 - /'; \
         else echo '/dev/stub 4096 409 3687 10% /'; fi",
        c = count.display()
    );
    let dfdir = df_stub(tmp.path(), &body);
    let (log, ok, json) = run_reaper(&script, &dfdir);
    assert!(!ok, "an unmeasured start must exit non-zero: {log}");
    assert!(log.contains("byte budget NOT MEASURED"), "{log}");
    assert!(log.contains("FAILED: byte budget NOT MEASURED"), "{log}");
    assert!(!log.contains("still"), "{log}");
    assert!(dead.exists(), "must delete nothing: {log}");
    assert_eq!(json["target_met"], 0, "{json}");
    assert_eq!(json["tier"], "unmeasured", "{json}");
    assert_eq!(json["health"], "unmeasured", "{json}");
}

/// A valid START read under the watermark (10%) runs no rule. The FINAL read is
/// unmeasured (`-`): the pass must still exit non-zero, report unmeasured, and delete
/// nothing. Before the exit guard covered it, this exited 0.
#[test]
fn a_valid_under_watermark_start_then_unmeasured_final_read_fails_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let dead = mk_target(&root, "dead");
    let script = script_over(tmp.path(), &[("fixture", &root)]);
    // Read 1 (start) is 10%; every read after it is `-`.
    let count = tmp.path().join("df-count");
    let body = format!(
        "{HEADER}\nn=$(cat '{c}' 2>/dev/null || echo 0); n=$((n+1)); echo $n > '{c}'; \
         if [ \"$n\" -eq 1 ]; then echo '/dev/stub 4096 409 3687 10% /'; \
         else echo '/dev/stub 4096 409 3687 - /'; fi",
        c = count.display()
    );
    let dfdir = df_stub(tmp.path(), &body);
    let (log, ok, json) = run_reaper(&script, &dfdir);
    assert!(!ok, "an unmeasured final read must exit non-zero: {log}");
    assert!(log.contains("FAILED: byte budget NOT MEASURED"), "{log}");
    assert!(dead.exists(), "must delete nothing: {log}");
    assert_eq!(json["target_met"], 0, "{json}");
    assert_eq!(json["tier"], "unmeasured", "{json}");
    assert_eq!(json["health"], "unmeasured", "{json}");
}

/// A byte read that turns unmeasured AFTER the pass has started
/// stops the candidate loop BEFORE any rm, and no later rule runs. The stub answers
/// the first read (90% used) and prints `-` for every read after it. Each rule has
/// idle dead targets; all of them must survive.
#[test]
fn an_unmeasured_reread_mid_pass_deletes_nothing_and_runs_no_later_rule() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
    let targets: Vec<_> = (0..50)
        .map(|i| mk_target(&a, &format!("dead{i:02}")))
        .chain((0..5).map(|i| mk_target(&b, &format!("dead{i:02}"))))
        .collect();
    let marker = tmp.path().join("df-called");
    let body = format!(
        "{HEADER}\nif [ -e '{m}' ]; then echo '/dev/stub 4 3 1 - /'; \
         else touch '{m}'; echo '/dev/stub 4 3 1 90% /'; fi",
        m = marker.display()
    );
    let dfdir = df_stub(tmp.path(), &body);
    let script = script_over(tmp.path(), &[("first", &a), ("second", &b)]);
    let (log, ok, json) = run_reaper(&script, &dfdir);
    assert!(!ok, "a mid-pass unmeasured read must exit non-zero: {log}");
    assert!(
        log.contains("mid-pass"),
        "the loop must reach the re-read: {log}"
    );
    assert!(
        !log.contains("rule second: scanning"),
        "no later rule may run: {log}"
    );
    for d in &targets {
        assert!(d.exists(), "must delete nothing: {} {log}", d.display());
    }
    assert_eq!(json["used_pct_before"], 90, "{json}");
    assert!(json["used_pct_after"].is_null(), "{json}");
}
