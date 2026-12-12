//! FS-0992 round 2: the inode budget end to end, through the generated reaper.
//! Split out of execution.rs to keep each file under the 500-line cap.

use super::exec_bounded::{status_json, write_shim};
use super::execution::mk_target;
use super::*;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

/// FS-0992: inodes alone can trigger a pass, and a failed pass names the inode budget.
/// Bytes are at 10% (below the trigger and the byte target); inodes are at 95%
/// against a 92% target.
#[test]
fn an_inode_only_breach_triggers_a_pass_and_is_named_when_it_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let dfdir = tmp.path().join("dfstub");
    std::fs::create_dir_all(&dfdir).unwrap();
    let df = dfdir.join("df");
    std::fs::write(
        &df,
        "#!/bin/sh\ncase \"$2\" in\n-i) echo 'Filesystem Inodes IUsed IFree IUse% Mounted on'; echo '/dev/stub 100 95 5 95% /';;\n*) echo 'Filesystem 1024-blocks Used Available Capacity Mounted on'; echo '/dev/stub 4096 409 3687 10% /';;\nesac\n",
    )
    .unwrap();
    std::fs::set_permissions(&df, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut r = res();
    r.budget.high_watermark_pct = Some(85);
    r.budget.target_free_pct = Some(20);
    r.budget.inode_target_pct = Some(92);
    let script = tmp.path().join("reaper.sh");
    std::fs::write(&script, reaper_script(&r).expect("script")).unwrap();
    let status = tmp.path().join("status.json");
    let path = format!("{}:{}", dfdir.display(), std::env::var("PATH").unwrap());
    let out = Command::new("sh")
        .arg(&script)
        .env("TMPDIR", tmp.path())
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
    assert!(log.contains("inodes 95% used"), "{log}");
    assert!(log.contains("inode budget target 92% not met"), "{log}");
    assert!(
        !log.contains("byte budget target"),
        "bytes were fine: {log}"
    );
    assert!(
        !out.status.success(),
        "a failed inode target must exit non-zero: {log}"
    );
}

// ---- FS-0992 round 2: every walk is bounded and every unmeasured input fails closed.

/// A reaper whose byte watermark is 85% and whose inode target is `target`, with
/// one cargo-target reclaim rule over `root`.
pub(super) fn inode_reaper(
    dir: &std::path::Path,
    target: Option<u8>,
    root: &std::path::Path,
) -> std::path::PathBuf {
    let mut r = res();
    r.budget.high_watermark_pct = Some(85);
    r.budget.target_free_pct = Some(20);
    r.budget.inode_target_pct = target;
    r.budget.reclaim = vec![ReclaimRule {
        name: "fixture".into(),
        roots: vec![root.to_string_lossy().into_owned()],
        kind: ReclaimKind::CargoTarget,
        min_idle_minutes: 1,
        max_age: None,
        idle_days: None,
    }];
    let script = dir.join("reaper.sh");
    std::fs::write(&script, reaper_script(&r).expect("script")).unwrap();
    script
}

/// Run the reaper with a `df` stub whose `-i` data row is `inode_row` (None: no
/// row at all). Bytes are at 10%. Returns the output and whether the run succeeded.
fn run_with_inode_row(
    script: &std::path::Path,
    status: &std::path::Path,
    inode_row: Option<&str>,
) -> (String, bool) {
    run_with_inode_row_env(script, status, inode_row, &[])
}

fn run_with_inode_row_env(
    script: &std::path::Path,
    status: &std::path::Path,
    inode_row: Option<&str>,
    env: &[(&str, &str)],
) -> (String, bool) {
    let row = inode_row.map_or_else(|| ":".to_string(), |r| format!("echo '{r}'"));
    let body = format!(
        "case \"$2\" in\n-i) echo 'Filesystem Inodes IUsed IFree IUse% Mounted on'; {row};;\n*) echo 'Filesystem 1024-blocks Used Available Capacity Mounted on'; echo '/dev/stub 4096 409 3687 10% /';;\nesac"
    );
    let dir = script.parent().unwrap();
    let stub = write_shim(dir, "inodestub", "df", &body);
    let path = format!("{}:{}", stub.display(), std::env::var("PATH").unwrap());
    let out = Command::new("sh")
        .arg(script)
        .env("TMPDIR", dir)
        .env("PATH", &path)
        .env("FORJAR_BUDGET_EXECUTE", "1")
        .env("FORJAR_BUDGET_STATUS", status)
        .envs(env.iter().copied())
        .output()
        .expect("run reaper");
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (log, out.status.success())
}

/// FS-0992 item 4: an inode read that is not a plain 0..100 integer is NOT
/// MEASURED. The pass claims nothing, deletes nothing and exits non-zero, and the
/// heartbeat stays valid JSON with null for the unmeasured value.
#[test]
fn an_unmeasured_inode_read_fails_closed_and_keeps_the_heartbeat_valid() {
    for (row, label) in [
        (Some("/dev/stub 100 50 50 - /"), "dash"),
        (Some("/dev/stub 100 50 50 abc /"), "abc"),
        (None, "no row"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("src");
        let dead = mk_target(&root, "dead");
        let script = inode_reaper(tmp.path(), Some(92), &root);
        let status = tmp.path().join("status.json");
        let (log, ok) = run_with_inode_row(&script, &status, row);
        assert!(
            !ok,
            "{label}: an unmeasured inode read must exit non-zero: {log}"
        );
        assert!(log.contains("NOT MEASURED"), "{label}: {log}");
        assert!(
            dead.exists(),
            "{label}: an unmeasured inode read must delete nothing: {log}"
        );
        let json = status_json(&status);
        assert!(
            json["inodes_used_pct"].is_null(),
            "{label}: unmeasured inodes must be null in the heartbeat: {json}"
        );
    }
}

/// FS-0992 item 4, opt-in: with no inode target set, an unmeasured inode read is
/// not a failure (the budget is off), and the heartbeat is still valid JSON.
#[test]
fn an_unmeasured_inode_read_is_harmless_when_no_inode_target_is_set() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    mk_target(&root, "dead");
    let script = inode_reaper(tmp.path(), None, &root);
    let status = tmp.path().join("status.json");
    let (log, ok) = run_with_inode_row(&script, &status, Some("/dev/stub 100 50 50 - /"));
    assert!(ok, "no inode target means no inode failure: {log}");
    let json = status_json(&status);
    assert!(json["inodes_used_pct"].is_null(), "{json}");
    assert!(json["inode_target_pct"].is_null(), "{json}");
}

/// FS-0992 item 4, measured: 95% against a 92% target fails and names the inode
/// budget; 50% is met. The heartbeat carries the measured value.
#[test]
fn a_measured_inode_read_is_checked_against_the_target() {
    for (row, pct, expect_ok) in [
        ("/dev/stub 100 95 5 95% /", 95, false),
        ("/dev/stub 100 50 50 50% /", 50, true),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("src");
        mk_target(&root, "dead");
        let script = inode_reaper(tmp.path(), Some(92), &root);
        let status = tmp.path().join("status.json");
        let (log, ok) = run_with_inode_row(&script, &status, Some(row));
        assert_eq!(ok, expect_ok, "{pct}%: {log}");
        if !expect_ok {
            assert!(log.contains("inode budget target 92% not met"), "{log}");
        }
        assert_eq!(status_json(&status)["inodes_used_pct"], pct, "{log}");
    }
}

/// FS-0992 item 5: bytes are at 10% (no byte pass) and inodes at 95% against a
/// 92% target, so 30 of 1000 inodes must go. One idle candidate frees about 21
/// inodes, so the target cannot be reached and the pass must delete nothing. The
/// byte-only reach test (forjar#669) would call this reachable.
#[test]
fn an_inode_target_no_candidate_set_can_reach_deletes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let dead = mk_target(&root, "dead");
    for i in 0..19 {
        std::fs::write(dead.join(format!("f{i}")), "x").unwrap();
    }
    let script = inode_reaper(tmp.path(), Some(92), &root);
    let status = tmp.path().join("status.json");
    let (log, ok) = run_with_inode_row(&script, &status, Some("/dev/stub 1000 950 50 95% /"));
    assert!(!ok, "an unreachable inode target must exit non-zero: {log}");
    assert!(
        log.contains("UNREACHABLE"),
        "the log must say UNREACHABLE: {log}"
    );
    assert!(
        !log.contains("byte budget target"),
        "bytes were fine, so no byte budget may be named: {log}"
    );
    assert!(
        dead.exists(),
        "an unreachable inode target must delete nothing: {log}"
    );
}

/// FS-0992 item 6: the reach scan runs under the pass deadline too. With the
/// deadline already past, the reach scan says NOT MEASURED and deletes nothing.
#[test]
fn the_reach_scan_past_the_pass_deadline_says_not_measured() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let dead = mk_target(&root, "dead");
    let script = inode_reaper(tmp.path(), Some(92), &root);
    let status = tmp.path().join("status.json");
    let (log, _) = run_with_inode_row_env(
        &script,
        &status,
        Some("/dev/stub 1000 950 50 95% /"),
        &[("FORJAR_BUDGET_PASS_SECS", "0")],
    );
    assert!(
        log.lines()
            .any(|l| l.contains("reach") && l.contains("NOT MEASURED")),
        "the reach scan past its deadline must say NOT MEASURED: {log}"
    );
    assert!(dead.exists(), "{log}");
}

/// Positive control for the reach test: a candidate that frees about 42 inodes
/// (more than the 30 needed) is reachable, so the estimate does not block every pass.
#[test]
fn an_inode_target_a_candidate_set_can_reach_is_pursued() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let dead = mk_target(&root, "dead");
    // The idle check reads every regular file, so the 40 files must be aged too,
    // or the candidate is "active" and kept.
    let files: Vec<_> = (0..40).map(|i| dead.join(format!("f{i}"))).collect();
    for f in &files {
        std::fs::write(f, "x").unwrap();
    }
    let old = Command::new("touch")
        .args(["-d", "2 days ago"])
        .args(&files)
        .status()
        .unwrap();
    assert!(old.success());
    let script = inode_reaper(tmp.path(), Some(92), &root);
    let status = tmp.path().join("status.json");
    let (log, _) = run_with_inode_row(&script, &status, Some("/dev/stub 1000 950 50 95% /"));
    assert!(
        !dead.exists(),
        "a reachable inode target must reclaim the candidate: {log}"
    );
}
