//! FS-0992 round 3: an unmeasured read fails closed, for bytes and for inodes, at the
//! start of a pass and when a re-read turns unmeasured mid-pass.
//! Split out of exec_inode.rs to keep each file under the 500-line cap.

use super::exec_bounded::{status_json, write_shim};
use super::exec_inode::inode_reaper;
use super::execution::{mk_target, script_for};
use super::*;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The `df` table header for byte reads (`df -P -k`).
const BYTES_HEAD: &str = "echo 'Filesystem 1024-blocks Used Available Capacity Mounted on'";
/// The `df` table header for inode reads (`df -P -i`).
const INODES_HEAD: &str = "echo 'Filesystem Inodes IUsed IFree IUse% Mounted on'";

/// A shell statement that prints a `df` table: `head`, then `row`.
fn df_out(head: &str, row: &str) -> String {
    format!("{head}; echo '{row}'")
}

/// A shell statement whose first call runs `first` and every later call `later`.
/// The count lives in `counter`, so it survives the reaper's subshells.
fn counted(counter: &Path, first: &str, later: &str) -> String {
    let c = counter.display();
    format!(
        "n=$(cat '{c}' 2>/dev/null || echo 0); n=$((n+1)); echo $n >'{c}'; \
         if [ $n -eq 1 ]; then {first}; else {later}; fi"
    )
}

/// Run `script` with a `df` stub on PATH: `-k` runs the `bytes` statement and `-i`
/// the `inodes` one. Returns the log and whether the run succeeded.
fn run_with_df(dir: &Path, script: &Path, bytes: &str, inodes: &str) -> (String, bool) {
    let body = format!("case \"$2\" in\n-k) {bytes};;\n*) {inodes};;\nesac");
    let stub = write_shim(dir, "dfstub", "df", &body);
    let path = format!("{}:{}", stub.display(), std::env::var("PATH").unwrap());
    let out = Command::new("sh")
        .arg(script)
        .env("TMPDIR", dir)
        .env("PATH", &path)
        .env("FORJAR_BUDGET_EXECUTE", "1")
        .env("FORJAR_BUDGET_STATUS", dir.join("status.json"))
        .output()
        .expect("run reaper");
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (log, out.status.success())
}

/// Run the reaper with a `df` stub whose `-k` data row is `byte_row` (None: header
/// only). The inode read is valid (10%) and no inode target is set.
fn run_with_byte_row(
    script: &std::path::Path,
    status: &std::path::Path,
    byte_row: Option<&str>,
) -> (String, bool) {
    let row = byte_row.map_or_else(|| ":".to_string(), |r| format!("echo '{r}'"));
    let body = format!(
        "case \"$2\" in\n-k) echo 'Filesystem 1024-blocks Used Available Capacity Mounted on'; {row};;\n*) echo 'Filesystem Inodes IUsed IFree IUse% Mounted on'; echo '/dev/stub 100 10 90 10% /';;\nesac"
    );
    let dir = script.parent().unwrap();
    let stub = write_shim(dir, "bytestub", "df", &body);
    let path = format!("{}:{}", stub.display(), std::env::var("PATH").unwrap());
    let out = Command::new("sh")
        .arg(script)
        .env("TMPDIR", dir)
        .env("PATH", &path)
        .env("FORJAR_BUDGET_EXECUTE", "1")
        .env("FORJAR_BUDGET_STATUS", status)
        .output()
        .expect("run reaper");
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (log, out.status.success())
}

/// FS-0992 round 3: a byte read that is not a plain integer is NOT MEASURED. The
/// pass runs no rule, deletes nothing and exits non-zero, and the heartbeat stays
/// valid JSON with null for the unmeasured figures. The old `${1:-0}` default read
/// such a figure as 0% used, which is "met".
#[test]
fn an_unmeasured_byte_read_fails_closed_and_keeps_the_heartbeat_valid() {
    for (row, label) in [
        (Some("/dev/stub - - - - /"), "dash"),
        (Some("/dev/stub 4096 abc 3687 abc /"), "abc"),
        (None, "no row"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("src");
        let dead = mk_target(&root, "dead");
        let script = inode_reaper(tmp.path(), None, &root);
        let status = tmp.path().join("status.json");
        let (log, ok) = run_with_byte_row(&script, &status, row);
        assert!(
            !ok,
            "{label}: an unmeasured byte read must exit non-zero: {log}"
        );
        assert!(log.contains("byte budget NOT MEASURED"), "{label}: {log}");
        assert!(
            dead.exists(),
            "{label}: an unmeasured byte read must delete nothing: {log}"
        );
        let json = status_json(&status);
        assert!(
            json["used_pct_before"].is_null() && json["used_pct_after"].is_null(),
            "{label}: unmeasured bytes must be null in the heartbeat: {json}"
        );
    }
}

/// A dead target with a 64 KiB payload. The payload keeps the reach scan from
/// deciding the target is unreachable, so the rule's candidates are really walked.
fn mk_big_target(root: &Path, name: &str) -> PathBuf {
    let d = mk_target(root, name);
    let payload = d.join("payload.bin");
    std::fs::write(&payload, vec![0u8; 64 * 1024]).unwrap();
    let st = Command::new("touch")
        .args(["-d", "2 days ago"])
        .arg(&payload)
        .arg(&d)
        .status()
        .unwrap();
    assert!(st.success());
    d
}

/// A reclaim rule over `root` that reclaims idle cargo targets.
fn cargo_rule(name: &str, root: &Path) -> ReclaimRule {
    ReclaimRule {
        name: name.into(),
        roots: vec![root.to_string_lossy().into_owned()],
        kind: ReclaimKind::CargoTarget,
        min_idle_minutes: 1,
        max_age: None,
        idle_days: None,
    }
}

/// A reaper script for `rules`: byte trigger 85%, byte target 80%, and `inode_target`.
fn reaper_for(dir: &Path, rules: Vec<ReclaimRule>, inode_target: Option<u8>) -> PathBuf {
    let mut r = res();
    r.budget.high_watermark_pct = Some(85);
    r.budget.target_free_pct = Some(20);
    r.budget.inode_target_pct = inode_target;
    r.budget.reclaim = rules;
    let script = dir.join("reaper.sh");
    std::fs::write(&script, reaper_script(&r).expect("script")).unwrap();
    script
}

/// FS-0992 item 1: the byte read is 90% when the pass starts and `-` on the first
/// candidate's re-read. The pass must stop before any `rm`: all 50 idle candidates
/// of the first rule survive, the pass exits non-zero, and the second rule never runs.
#[test]
fn a_byte_read_that_turns_unmeasured_mid_pass_deletes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("first");
    let root2 = tmp.path().join("second");
    let first: Vec<PathBuf> = (0..50)
        .map(|i| mk_big_target(&root, &format!("dead{i:02}")))
        .collect();
    let second: Vec<PathBuf> = (0..50)
        .map(|i| mk_big_target(&root2, &format!("dead{i:02}")))
        .collect();
    let script = reaper_for(
        tmp.path(),
        vec![cargo_rule("first", &root), cargo_rule("second", &root2)],
        None,
    );
    let counter = tmp.path().join("dfcount");
    let bytes = counted(
        &counter,
        &df_out(BYTES_HEAD, "/dev/stub 4096 3686 410 90% /"),
        &df_out(BYTES_HEAD, "/dev/stub - - - - /"),
    );
    let (log, ok) = run_with_df(
        tmp.path(),
        &script,
        &bytes,
        &df_out(INODES_HEAD, "/dev/stub 100 10 90 10% /"),
    );
    assert!(
        !ok,
        "a mid-pass NOT MEASURED read must exit non-zero: {log}"
    );
    assert!(
        log.contains("rule first: scanning"),
        "the rule must run: {log}"
    );
    assert!(log.contains("NOT MEASURED"), "{log}");
    for d in first.iter().chain(second.iter()) {
        assert!(
            d.exists(),
            "{} was deleted after an unmeasured read: {log}",
            d.display()
        );
    }
    assert!(
        !log.contains("rule second: scanning"),
        "no later rule may run after the stop: {log}"
    );
}

/// FS-0992 item 1, inode figure: bytes are fine, inodes are 95% against a 92% target
/// at the start and `-` on the first re-read. The same stop applies: nothing is
/// deleted and the pass exits non-zero.
#[test]
fn an_inode_read_that_turns_unmeasured_mid_pass_deletes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("first");
    let dead: Vec<PathBuf> = (0..50)
        .map(|i| mk_big_target(&root, &format!("dead{i:02}")))
        .collect();
    let script = reaper_for(tmp.path(), vec![cargo_rule("first", &root)], Some(92));
    let counter = tmp.path().join("dfcount");
    let inodes = counted(
        &counter,
        &df_out(INODES_HEAD, "/dev/stub 100 95 5 95% /"),
        &df_out(INODES_HEAD, "/dev/stub 100 - - - - /"),
    );
    let (log, ok) = run_with_df(
        tmp.path(),
        &script,
        &df_out(BYTES_HEAD, "/dev/stub 4096 409 3687 10% /"),
        &inodes,
    );
    assert!(
        !ok,
        "a mid-pass inode NOT MEASURED read must exit non-zero: {log}"
    );
    assert!(
        log.contains("rule first: scanning"),
        "the rule must run: {log}"
    );
    for d in &dead {
        assert!(
            d.exists(),
            "{} was deleted after an unmeasured inode read: {log}",
            d.display()
        );
    }
}

/// FS-0992 item 2: the exit trap removes the pass's own files and never runs
/// `rm -rf`. The text check is the one that fails if `rm -rf` is put back; the run
/// checks that the work dir is gone afterwards.
#[test]
fn the_exit_trap_removes_its_own_files_without_rm_rf() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("src");
    let script_text = script_for(&root.to_string_lossy(), ReclaimKind::CargoTarget);
    let cleanup = script_text
        .lines()
        .find(|l| l.starts_with("fb_cleanup()"))
        .expect("fb_cleanup is defined");
    assert!(
        !cleanup.contains("rm -rf"),
        "fb_cleanup must not rm -rf: {cleanup}"
    );
    assert!(
        cleanup.contains("rm -f"),
        "fb_cleanup removes files with rm -f: {cleanup}"
    );

    let script = tmp.path().join("reaper.sh");
    std::fs::write(&script, &script_text).unwrap();
    Command::new("sh")
        .arg(&script)
        .env("TMPDIR", tmp.path())
        .env("FORJAR_BUDGET_PASS_SECS", "0")
        .env("FORJAR_BUDGET_STATUS", tmp.path().join("status.json"))
        .output()
        .expect("run reaper");
    let leftover: Vec<String> = std::fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("forjar-disk-budget."))
        .collect();
    assert!(
        leftover.is_empty(),
        "the work dir must be removed: {leftover:?}"
    );
}
