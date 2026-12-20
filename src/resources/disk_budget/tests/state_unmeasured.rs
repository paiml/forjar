//! State query fails closed: a `df` figure that is not a plain integer is
//! reported as `disk_budget_tier=unmeasured`, never `ok`. The state query and
//! the reaper must agree that an unreadable disk is not a healthy disk.

use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A `df` stub on PATH: the header, then the one data line under test.
fn df_stub(dir: &Path, data_line: &str) -> PathBuf {
    let dfdir = dir.join("dfstub");
    std::fs::create_dir_all(&dfdir).unwrap();
    let df = dfdir.join("df");
    let body = format!(
        "#!/bin/sh\ncase \" $* \" in *\" -i \"*) echo 'Filesystem Inodes IUsed IFree IUse% Mounted on'; echo '/dev/stub 1000000 1 999999 1% /'; exit 0;; esac\necho 'Filesystem 1024-blocks Used Available Capacity Mounted on'\necho '{data_line}'\n"
    );
    std::fs::write(&df, body).unwrap();
    std::fs::set_permissions(&df, std::fs::Permissions::from_mode(0o755)).unwrap();
    dfdir
}

/// Run the emitted state query with the stubbed `df`; return its tier line.
fn tier_line(data_line: &str) -> String {
    let tmp = tempfile::tempdir().unwrap();
    let dfdir = df_stub(tmp.path(), data_line);
    let script = state_query_script(&res());
    let path = format!("{}:{}", dfdir.display(), std::env::var("PATH").unwrap());
    let out = Command::new("sh")
        .arg("-c")
        .arg(&script)
        .env("PATH", &path)
        .output()
        .expect("run state query");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    stdout
        .lines()
        .find(|l| l.starts_with("disk_budget_tier="))
        .unwrap_or("<no tier line>")
        .to_string()
}

/// (case, df data line, expected tier line). The 15-digit and negative rows
/// mirror the reaper's bounds: a negative Available figure is 0 GiB, still measured.
#[rustfmt::skip]
const CASES: &[(&str, &str, &str)] = &[
    ("empty figure", "", "disk_budget_tier=unmeasured"),
    ("Use% is -", "/dev/stub 4 3 60000000 - /", "disk_budget_tier=unmeasured"),
    ("Use% has letters", "/dev/stub 4 3 60000000 abc /", "disk_budget_tier=unmeasured"),
    ("Use% over 100", "/dev/stub 4 3 60000000 101% /", "disk_budget_tier=unmeasured"),
    ("Available is -", "/dev/stub 4 3 - 10% /", "disk_budget_tier=unmeasured"),
    ("Available has letters", "/dev/stub 4 3 abc 10% /", "disk_budget_tier=unmeasured"),
    ("Available over 15 digits", "/dev/stub 4 3 1234567890123456 10% /", "disk_budget_tier=unmeasured"),
    ("healthy disk stays ok", "/dev/stub 4 3 60000000 10% /", "disk_budget_tier=ok"),
    ("pressure still classed", "/dev/stub 4 3 60000000 90% /", "disk_budget_tier=pressure"),
    ("negative Available is 0 GiB, critical", "/dev/stub 4 3 -5000 100% /", "disk_budget_tier=critical"),
];

#[test]
fn state_query_reports_unmeasured_not_ok_when_df_gives_no_figure() {
    for &(case, data_line, expected) in CASES {
        let got = tier_line(data_line);
        assert_eq!(got, expected, "{case}: df line {data_line:?}");
    }
}
