//! FS-0992 round 3: an unmeasured BYTE read fails closed, the same as the inode read.
//! Split out of exec_inode.rs to keep each file under the 500-line cap.

use super::exec_bounded::{status_json, write_shim};
use super::exec_inode::inode_reaper;
use super::execution::mk_target;
use std::process::Command;

/// Run the reaper with a `df -k` stub whose data row is `byte_row` (None: header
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
