use super::exec_unmeasured::{df_stub, run_reaper};
use super::*;
use std::path::{Path, PathBuf};
use std::process::Command;

fn limited(pct: Option<u8>) -> Resource {
    let mut r = res();
    r.budget.inode_high_watermark_pct = pct;
    r
}

fn two_figures(dir: &Path, bytes: &str, inodes: &str) -> PathBuf {
    let body = format!(
        "echo header\ncase \" $* \" in *' -i '*) echo '/dev/stub 9 9 9 {inodes} /' ;; *) echo '/dev/stub 4 3 {bytes} /' ;; esac"
    );
    df_stub(dir, &body)
}

fn first_line(dir: &Path, script: &str, bytes: &str, inodes: &str) -> (Option<i32>, String) {
    let stub = two_figures(dir, bytes, inodes);
    let path = format!("{}:{}", stub.display(), std::env::var("PATH").unwrap());
    let mut sh = Command::new("sh");
    let out = sh.args(["-c", script]).env("PATH", path).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let line = text.lines().next().unwrap_or_default().to_string();
    (out.status.code(), line)
}

fn with_paths(script: String, to: [&str; 3]) -> String {
    let from = [script_path("/"), service_path("/"), timer_path("/")];
    let pairs = from.iter().zip(to);
    pairs.fold(script, |s, (f, t)| s.replace(f, t))
}

const FREE: &str = "60000000 10%";
/// (bytes, inodes, tier, word of the check) with a limit of 90. A name with a space moves the columns.
#[rustfmt::skip]
const CASES: &[(&str, &str, &str, &str)] = &[
    (FREE, "89%", "ok", "present"),
    (FREE, "90%", "pressure", "over-budget"),
    (FREE, "-", "unmeasured", "unmeasured"),
    ("60000000 85%", "10%", "pressure", "over-budget"),
    ("5 85%", "-", "critical", "over-budget"),
    ("60000000 85%", "-", "pressure", "over-budget"),
    ("- -", "10%", "unmeasured", "unmeasured"),
    (FREE, "Share 900 890 10 99%", "pressure", "over-budget"),
    (FREE, "Share 900 9 891 1%", "ok", "present"),
    (FREE, "Share 0 0 0 -", "unmeasured", "unmeasured"),
];
#[test]
fn the_inode_limit_is_part_of_the_tier_and_of_the_check() {
    let dir = tempfile::tempdir().unwrap();
    let r = limited(Some(90));
    let file = dir.path().join("installed");
    std::fs::write(&file, "").unwrap();
    let check = with_paths(check_script(&r), [file.to_str().unwrap(); 3]);
    assert!(check.contains("inode_limit_pct=90\" >&2"), "{check}");
    for &(bytes, inodes, tier, word) in CASES {
        let got = first_line(dir.path(), &state_query_script(&r), bytes, inodes).1;
        assert_eq!(got, format!("disk_budget_tier={tier}"), "{bytes}/{inodes}");
        let code = i32::from(word != "present");
        let got = first_line(dir.path(), &check, bytes, inodes);
        assert_eq!(got, (Some(code), word.to_string()), "{bytes} / {inodes}");
    }
}

#[test]
fn a_reaper_pass_writes_the_same_tier() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = limited(Some(90));
    r.budget.reclaim[0].roots = vec![dir.path().join("src").display().to_string()];
    let script = dir.path().join("reaper.sh");
    std::fs::write(&script, reaper_script(&r).unwrap()).unwrap();
    let (log, ok, json) = run_reaper(&script, &two_figures(dir.path(), FREE, "95%"));
    assert!(ok && json["tier"] == "pressure", "{json}: {log}");
    assert!(log.contains("inodes_used_pct=95"), "{log}");
}

const BYTES_CHECK: &str = r#"set -u
if [ ! -f SCR ] || [ ! -f SVC ] || [ ! -f TMR ]; then echo 'absent'; echo 'the reclaim script or one of its units is not installed' >&2; exit 1; fi
set -- $(df -P -k '/' 2>/dev/null | awk 'NR==2{for (i=5; i<=NF; i++) if ($i ~ /^[0-9]+%$/ && $(i-1) ~ /^-?[0-9]+$/ && $(i-2) ~ /^[0-9]+$/ && $(i-3) ~ /^[0-9]+$/) {sub(/%/,"",$i); print $i, $(i-1); exit}}')
USED=$(awk -v v="${1-}" 'BEGIN{if (v ~ /^[0-9]+$/ && length(v) <= 3 && v + 0 <= 100) printf "%d", v}')
echo "used_pct=$USED free_kb=${2-} limit_pct=85" >&2
if [ -z "$USED" ]; then echo 'unmeasured'; exit 1; fi
if [ "$USED" -lt 85 ]; then echo 'present'; else echo 'over-budget'; exit 1; fi
"#;

#[test]
fn a_budget_without_the_limit_does_not_read_inodes() {
    let r = limited(None);
    let check = with_paths(check_script(&r), ["SCR", "SVC", "TMR"]);
    assert_eq!(check, BYTES_CHECK);
    assert!(!state_query_script(&r).contains("df -P -i"));
    assert!(!reaper_script(&r).unwrap().contains("df -P -i"));
    let dir = tempfile::tempdir().unwrap();
    let got = first_line(dir.path(), &state_query_script(&r), FREE, "-").1;
    assert_eq!(got, "disk_budget_tier=ok");
}

#[test]
fn the_limit_is_a_known_field_from_1_to_99() {
    let r: DiskBudgetSpec =
        serde_yaml_ng::from_str("budget_inode_high_watermark_pct: 90\n").unwrap();
    assert_eq!(r.inode_high_watermark_pct, Some(90));
    for bad in [0, 100] {
        let err = budget_of(&limited(Some(bad))).unwrap_err();
        assert!(err.contains("inode_high_watermark_pct"), "{err}");
    }
    let ok = |n| budget_of(&limited(Some(n))).is_ok();
    assert!(ok(1) && ok(99));
    let yaml = "resources:\n  d:\n    budget_inode_high_watermark_pct: 90\n";
    let unknown = crate::core::parser::unknown_fields::detect_unknown_fields(yaml);
    assert!(unknown.unwrap().is_empty());
}
