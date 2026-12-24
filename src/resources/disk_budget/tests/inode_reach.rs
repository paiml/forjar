//! An inode target that the eligible candidates cannot reach deletes nothing for inodes.

use super::exec_unmeasured::{df_stub, run_reaper};
use super::execution::mk_target;
use super::*;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) type S = &'static str;
pub(super) type Case = (S, u64, u64, S, S, (S, S), (usize, bool), S, S, S);
const FIND_FAILS: (S, S) = (
    "find",
    "case \"$*\" in *%D*) echo 1 1 1 f; exit 1 ;; *) PATH=/usr/bin:/bin exec find \"$@\" ;; esac",
);
const OTHER_FS: (S, S) = (
    "stat",
    "case \"$*\" in '-c %d '*/two) echo 999999 ;; '-c %d '*/link) echo 1 ;; *) PATH=/usr/bin:/bin exec stat \"$@\" ;; esac",
);
const SLOW_FIND: (S, S) = (
    "find",
    "case \"$*\" in *'-maxdepth 7'*) exit 124 ;; *) PATH=/usr/bin:/bin exec find \"$@\" ;; esac",
);
/// (case, KiB, total inodes, byte and inode used-% before/after a delete, extra stub,
/// (deleted of 2, exit 0), tier, health, log parts; `!` = absent). The candidates hold 4 inodes.
#[rustfmt::skip]
const CASES: &[Case] = &[
    ("reachable", 40, 40, "10 10", "90 70", ("", ""), (1, true), "ok", "effective", "!UNREACHABLE|!NOT MEASURED"),
    ("unreachable alone", 40, 100, "10 10", "90 90", ("", ""), (0, false), "pressure", "inert", "needs 10 inodes freed, all eligible candidates hold 4; shortfall 6 - deleting nothing|FAILED: UNREACHABLE: inode target 80%"),
    ("both, inodes unreachable", 40, 100, "90 70", "90 90", ("", ""), (1, false), "pressure", "effective", "shortfall 6 - going on for bytes only|FAILED: UNREACHABLE: inode target"),
    ("both, bytes unreachable", 60_000_000, 100, "90 90", "90 90", ("", ""), (0, false), "pressure", "inert", "UNREACHABLE: target 80%|!UNREACHABLE: inode"),
    ("find fails alone", 40, 40, "10 10", "90 70", FIND_FAILS, (0, false), "pressure", "inert", "NOT MEASURED (find failed|FAILED: inode reach NOT MEASURED"),
    ("find fails for both", 40, 40, "90 70", "90 90", FIND_FAILS, (1, false), "pressure", "effective", "going on for bytes only|FAILED: inode reach NOT MEASURED"),
    ("no inode total", 40, 0, "10 10", "90 70", ("", ""), (0, false), "pressure", "inert", "NOT MEASURED (df -i gave no inode total)"),
    ("walk not finished", 40, 40, "10 10", "90 70", SLOW_FIND, (0, false), "unmeasured", "unmeasured", "NOT MEASURED (walk not finished)"),
    ("other filesystem", 40, 40, "10 10", "90 70", OTHER_FS, (0, false), "pressure", "inert", "all eligible candidates hold 2;"),
    ("awk fails for the need", 40, 100, "10 10", "90 90", ("awk", "case \"$*\" in *n=t*) exit 1 ;; *) PATH=/usr/bin:/bin exec awk \"$@\" ;; esac"), (0, false), "pressure", "inert", "NOT MEASURED (awk gave no inode need)"),
    ("one folder met twice, as by a bind mount", 40, 100, "10 10", "90 90", ("find", "case \"$*\" in */two\\ *%D*) a=${1%two}one; shift; set -- \"$a\" \"$@\" ;; esac; PATH=/usr/bin:/bin exec find \"$@\""), (0, false), "pressure", "inert", "all eligible candidates hold 2;"),
];

/// Two idle targets, a budget named by a symlink on their filesystem, and stubs for one row.
pub(super) fn setup(
    tmp: &Path,
    case: &Case,
    tweak: fn(&mut Resource, &Path),
) -> (PathBuf, PathBuf, [PathBuf; 2]) {
    let &(_, kib, itotal, bytes, inodes, (tool, stub), ..) = case;
    let root = tmp.join("src");
    let dirs = [mk_target(&root, "one"), mk_target(&root, "two")];
    let mut r = res();
    std::os::unix::fs::symlink(tmp, tmp.join("link")).unwrap();
    r.path = Some(tmp.join("link").display().to_string());
    r.budget.inode_high_watermark_pct = Some(85);
    r.budget.inode_target_used_pct = Some(80);
    r.budget.reclaim[0].roots = vec![root.display().to_string()];
    r.budget.reclaim[0].min_idle_minutes = 1;
    tweak(&mut r, tmp);
    let script = tmp.join("reaper.sh");
    std::fs::write(&script, reaper_script(&r).unwrap()).unwrap();
    let [one, two] = [0, 1].map(|i| dirs[i].display().to_string());
    let body = format!(
        "case \" $* \" in *' -i '*) t={itotal}; set -- {inodes} ;; *) t={kib}; set -- {bytes} ;; esac\n\
         [ -d '{one}' ] && [ -d '{two}' ] || shift\n\
         echo header; echo \"/dev/stub $t 3 60000000 $1% /\""
    );
    let stubs = df_stub(tmp, &body);
    if !tool.is_empty() {
        let made = df_stub(&tmp.join(tool), stub).join("df");
        std::fs::rename(made, stubs.join(tool)).unwrap();
    }
    (script, stubs, dirs)
}

#[test]
fn an_inode_target_out_of_reach_deletes_nothing_for_inodes() {
    for case in CASES {
        let &(what, .., expected, tier, health, parts) = case;
        let tmp = tempfile::tempdir().unwrap();
        let (script, stubs, dirs) = setup(tmp.path(), case, |_, _| {});
        let (log, ok, json) = run_reaper(&script, &stubs);
        let deleted = dirs.iter().filter(|d| !d.exists()).count();
        assert_eq!((deleted, ok), expected, "{what}: {log}");
        assert_eq!(json["tier"], tier, "{what}: {log}");
        assert_eq!(json["health"], health, "{what}: {log}");
        assert_eq!(json["target_met"], i32::from(expected.1), "{what}: {log}");
        for p in parts.split('|') {
            let want = !p.starts_with('!');
            assert_eq!(
                log.contains(p.trim_start_matches('!')),
                want,
                "{what}: {p}: {log}"
            );
        }
    }
}

#[test]
fn dry_mode_shows_the_same_decision() {
    let tmp = tempfile::tempdir().unwrap();
    let (script, stubs, dirs) = setup(tmp.path(), &CASES[1], |_, _| {});
    let path = format!("{}:{}", stubs.display(), std::env::var("PATH").unwrap());
    let mut sh = Command::new("sh");
    let dry = sh
        .arg(script)
        .env("PATH", path)
        .env("FORJAR_BUDGET_DRY_RUN", "1");
    let out = dry.output().unwrap();
    let log = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && dirs.iter().all(|d| d.exists()),
        "{log}"
    );
    assert!(log.contains("shortfall 6 - deleting nothing"), "{log}");
    assert!(!log.contains("DRY-RUN would reclaim"), "{log}");
}

#[test]
fn a_script_without_the_target_has_no_guard() {
    let mut r = res();
    r.budget.inode_high_watermark_pct = Some(85);
    let without = reaper_script(&r).unwrap();
    r.budget.inode_target_used_pct = Some(80);
    let with = reaper_script(&r).unwrap();
    for code in "fb_held|fb_elsewhere|FB_ITOTAL|FB_IWHY|FB_IFAIL|stat -c %d".split('|') {
        assert!(with.contains(code) && !without.contains(code), "{code}");
    }
}
