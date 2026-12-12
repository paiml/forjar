//! Byte-budget fail-closed: a `df -P -k` figure that is not an integer is NOT
//! MEASURED. Nothing is deleted, the pass exits non-zero, and the heartbeat stays
//! valid JSON with null for the unmeasured figures.

use super::*;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

/// A reclaimable cargo target dir whose marker is two days old.
fn mk_target(root: &std::path::Path, name: &str) -> std::path::PathBuf {
    let d = root.join(name);
    std::fs::create_dir_all(&d).unwrap();
    let m = d.join(".rustc_info.json");
    std::fs::write(&m, "{}").unwrap();
    assert!(Command::new("touch")
        .args(["-d", "2 days ago"])
        .arg(&m)
        .status()
        .unwrap()
        .success());
    d
}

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

/// A byte read that is not a plain integer is NOT MEASURED. The pass runs
/// no rule, deletes nothing and exits non-zero, and the heartbeat stays valid JSON
/// with null for the unmeasured figures. The old `${1:-0}` default read such a
/// figure as 0% used, which is "met".
#[test]
fn an_unmeasured_byte_read_fails_closed_and_keeps_the_heartbeat_valid() {
    // Each figure is cleared on its own: a row can leave Use% unmeasured while the
    // free bytes are still a valid integer. Expected per row, in heartbeat order:
    // used before, used after, free GB before, free GB after (`None` is null).
    let (n, z, nine): (Option<u64>, Option<u64>, Option<u64>) = (None, Some(0), Some(9));
    let rows: [(&str, &str, [Option<u64>; 4]); 6] = [
        ("/dev/stub - - - - /", "dash", [n, n, n, n]),
        // Free bytes are 3687 KB: a valid integer, so free GB is 0, not null.
        ("/dev/stub 4096 abc 3687 abc /", "abc", [n, n, z, z]),
        // btrfs reports `-` in the Capacity column while the sizes are real.
        (
            "/dev/stub 4096 409 3687 - /",
            "btrfs dash use-percent",
            [n, n, z, z],
        ),
        ("", "no data row", [n, n, n, n]),
        // All digits, so it passed the integer check, but no shell arithmetic can
        // compare it. Use% is bounded to 1 to 3 digits and at most 100.
        (
            "/dev/stub 4096 409 3687 99999999999999999999% /",
            "20-digit use-percent",
            [n, n, z, z],
        ),
        // Use% 9 is measured; the 16-digit free figure is not, so free GB is null.
        (
            "/dev/stub 4096 409 9999999999999999 9% /",
            "16-digit free figure",
            [nine, nine, n, n],
        ),
    ];
    let keys = [
        "used_pct_before",
        "used_pct_after",
        "free_gb_before",
        "free_gb_after",
    ];
    for (row, label, want) in rows {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("src");
        let dead = mk_target(&root, "dead");
        let script = script_over(tmp.path(), &[("fixture", &root)]);
        let body = if row.is_empty() {
            ":".into()
        } else {
            format!("echo '{row}'")
        };
        let dfdir = df_stub(tmp.path(), &format!("{HEADER}\n{body}"));
        let (log, ok, json) = run_reaper(&script, &dfdir);
        assert!(!ok, "{label}: must exit non-zero: {log}");
        assert!(log.contains("byte budget NOT MEASURED"), "{label}: {log}");
        assert!(dead.exists(), "{label}: must delete nothing: {log}");
        for (key, expected) in keys.iter().zip(want) {
            match expected {
                Some(v) => assert_eq!(json[key].as_u64(), Some(v), "{label}: {key}: {json}"),
                None => assert!(json[key].is_null(), "{label}: {key} must be null: {json}"),
            }
        }
        assert_eq!(json["tier"], "unmeasured", "{label}: {json}");
        assert_eq!(json["target_met"], 0, "{label}: {json}");
    }
}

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

/// A halted pass whose FINAL read is a valid integer (90%, `-`, 10%) must
/// still report the heartbeat as unmeasured: the tier and health are not
/// "ok"/"effective", and the target is not claimed met, so the pass exits non-zero.
#[test]
fn a_halted_pass_reports_unmeasured_even_when_the_final_read_is_valid() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
    let targets: Vec<_> = (0..50)
        .map(|i| mk_target(&a, &format!("dead{i:02}")))
        .chain((0..5).map(|i| mk_target(&b, &format!("dead{i:02}"))))
        .collect();
    // Read 1 (start): 90%. Read 2 (first candidate re-read): `-`. Read 3+ (final): 10%.
    let count = tmp.path().join("df-count");
    let body = format!(
        "{HEADER}\nn=$(cat '{c}' 2>/dev/null || echo 0); n=$((n+1)); echo $n > '{c}'; \
         if [ \"$n\" -eq 1 ]; then echo '/dev/stub 4 3 1 90% /'; \
         elif [ \"$n\" -eq 2 ]; then echo '/dev/stub 4 3 1 - /'; \
         else echo '/dev/stub 4 3 1 10% /'; fi",
        c = count.display()
    );
    let dfdir = df_stub(tmp.path(), &body);
    let script = script_over(tmp.path(), &[("first", &a), ("second", &b)]);
    let (log, ok, json) = run_reaper(&script, &dfdir);
    assert!(!ok, "a halted pass must exit non-zero: {log}");
    assert!(log.contains("mid-pass"), "the halt must fire: {log}");
    assert!(!log.contains("rule second: scanning"), "{log}");
    for d in &targets {
        assert!(d.exists(), "must delete nothing: {} {log}", d.display());
    }
    assert_eq!(json["tier"], "unmeasured", "{json}");
    assert_eq!(json["health"], "unmeasured", "{json}");
    assert_eq!(json["target_met"], 0, "{json}");
}
