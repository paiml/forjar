//! Byte-budget fail-closed: a `df -P -k` figure that is not a plain integer is
//! NOT MEASURED (nothing deleted, exit 1, heartbeat says so). A negative Available figure is 0 and still measured; leading zeros are decimal.

use super::execution::mk_target;
use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) fn df_stub(dir: &Path, body: &str) -> PathBuf {
    let dfdir = dir.join("dfstub");
    std::fs::create_dir_all(&dfdir).unwrap();
    let df = dfdir.join("df");
    // These cases are about the BYTE figure. `df -i` answers healthy here so the
    // inode tier cannot change what they measure (inode cases live in the
    // falsification_disk_budget_inodes integration test).
    std::fs::write(
        &df,
        format!(
            "#!/bin/sh\ncase \" $* \" in *\" -i \"*) echo 'Filesystem Inodes IUsed IFree IUse% Mounted on'; echo '/dev/stub 1000000 1 999999 1% /'; exit 0;; esac\n{body}\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&df, std::fs::Permissions::from_mode(0o755)).unwrap();
    dfdir
}

/// Generate the reaper with one cargo-target rule per (name, root), 85% trigger.
pub(super) fn script_over(dir: &Path, roots: &[(&str, &Path)]) -> PathBuf {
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
pub(super) fn run_reaper(script: &Path, dfdir: &Path) -> (String, bool, serde_json::Value) {
    let status = script.with_extension("status.json");
    let path = format!("{}:{}", dfdir.display(), std::env::var("PATH").unwrap());
    let out = Command::new("sh")
        .arg(script)
        .env("PATH", &path)
        .env("FORJAR_BUDGET_EXECUTE", "1")
        .env("FORJAR_BUDGET_STATUS", &status)
        .output()
        .expect("run reaper");
    let log = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
    let text = std::fs::read_to_string(&status).expect("heartbeat written");
    let json = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("heartbeat is not JSON ({e}): {text}"));
    (log, out.status.success(), json)
}

pub(super) const HEADER: &str = "echo 'Filesystem 1024-blocks Used Available Capacity Mounted on'";

/// After a reclaim: 10% used, 57 GiB free (above the 50 GiB critical floor).
const RECOVERED: &str = "/dev/stub 4 3 60000000 10% /";

/// (case, first df line, later df line or None for the same, measured); an empty line prints no figure.
#[rustfmt::skip]
const CASES: &[(&str, &str, Option<&str>, bool)] = &[
    ("empty figure", "", None, false),
    ("Use% is -", "/dev/stub 4 3 1 - /", None, false),
    ("Use% has letters", "/dev/stub 4 3 1 abc /", None, false),
    ("Use% over 100", "/dev/stub 4 3 1 101% /", None, false),
    ("Available is -", "/dev/stub 4 3 - 90% /", None, false),
    ("Available has letters", "/dev/stub 4 3 abc 90% /", None, false),
    ("Available over 15 digits", "/dev/stub 4 3 1234567890123456 90% /", None, false),
    ("negative Available over 15 digits", "/dev/stub 4 3 -1234567890123456 100% /", None, false),
    ("1024-blocks is -", "/dev/stub - 3 1 90% /", None, false),
    ("1024-blocks over 15 digits", "/dev/stub 1234567890123456 3 1 90% /", None, false),
    ("first -, later valid", "/dev/stub 4 3 1 - /", Some("/dev/stub 4 3 1 10% /"), false),
    ("first valid, final -", "/dev/stub 4 3 1 10% /", Some("/dev/stub 4 3 1 - /"), false),
    ("negative Available at 100% still reclaims", "/dev/stub 0 3 -5000 100% /", Some(RECOVERED), true),
    ("leading zeros are decimal, not octal", "/dev/stub 0000 003 0009 090% /", Some(RECOVERED), true),
];

/// One table over the df-figure input class: unmeasured deletes nothing, exits 1; measured
/// reclaims (df call 2 stays high so the rule loop runs; call 3, the final read, recovers).
#[test]
fn every_df_figure_class_is_measured_or_fails_closed() {
    for &(case, first, later, measured) in CASES {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("src");
        let dead = mk_target(&root, "dead");
        let script = script_over(tmp.path(), &[("fixture", &root)]);
        let count = tmp.path().join("df-count");
        let second = later.filter(|_| !measured).unwrap_or(first);
        let body = format!(
            "{HEADER}\nn=$(cat '{c}' 2>/dev/null || echo 0); n=$((n+1)); echo $n > '{c}'; \
             case $n in 1) echo '{first}';; 2) echo '{second}';; *) echo '{}';; esac",
            later.unwrap_or(first),
            c = count.display(),
        );
        let dfdir = df_stub(tmp.path(), &body);
        let (log, ok, json) = run_reaper(&script, &dfdir);
        let ctx = format!("{case}: {log}");
        let (tier, health) = if measured {
            ("ok", "effective")
        } else {
            ("unmeasured", "unmeasured")
        };
        assert_eq!(ok, measured, "exit status: {ctx}");
        assert_eq!(json["target_met"], u8::from(measured), "{ctx}");
        assert_eq!(json["tier"], tier, "{ctx}");
        assert_eq!(json["health"], health, "{ctx}");
        assert_eq!(dead.exists(), !measured, "deleted: {ctx}");
        if measured {
            assert!(log.contains("reclaimed"), "{ctx}");
        } else {
            assert!(log.contains("FAILED: byte budget NOT MEASURED"), "{ctx}");
            assert!(!log.contains("still"), "{ctx}");
        }
    }
}

/// A byte read that turns unmeasured AFTER the pass starts stops the candidate loop
/// BEFORE any rm, and no later rule runs. The first read is 90% used, then `-`.
/// Each rule has idle dead targets; all of them must survive.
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
    assert!(log.contains("mid-pass"), "{log}");
    assert!(!log.contains("rule second: scanning"), "{log}");
    for d in &targets {
        assert!(d.exists(), "must delete nothing: {} {log}", d.display());
    }
    assert_eq!(json["used_pct_before"], 90, "{json}");
    assert!(json["used_pct_after"].is_null(), "{json}");
}
