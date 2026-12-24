use super::exec_unmeasured::{df_stub, run_reaper};
use super::execution::mk_target;
use super::*;

const SMALL: u64 = 40; // two folders are enough to reach the bytes target
type S = &'static str;
type Case = (S, u64, S, S, (usize, bool), S, S, S);
/// (case, KiB, byte and inode used-% per `df` call, (deleted of 2, exit 0), tier, health, log parts)
#[rustfmt::skip]
const CASES: &[Case] = &[
    ("stops at the target, du says 0", SMALL, "10", "90 90 70", (1, true), "ok", "effective", "reclaimed 0 bytes"),
    ("both limits are inclusive", SMALL, "10", "85 81 80", (1, true), "ok", "effective", "down to 80%"),
    ("below the limit", SMALL, "10", "84", (0, true), "ok", "idle", "under watermark"),
    ("never met", SMALL, "10", "90", (2, false), "pressure", "effective", "inodes 90% used after reclaim"),
    ("no inode figure", SMALL, "10", "-", (0, false), "unmeasured", "idle", "NOT MEASURED in this pass"),
    ("figure lost in the pass", SMALL, "10", "90 - 70", (0, false), "unmeasured", "unmeasured", "inode use NOT MEASURED mid-pass (df -i)"),
    ("bytes lost in a pass for inodes", SMALL, "10 -", "90", (0, false), "unmeasured", "unmeasured", "byte budget NOT MEASURED mid-pass (df -k)|FAILED: byte budget NOT MEASURED"),
    ("bytes lost at the end of a pass for inodes", SMALL, "10 10 10 -", "90", (2, false), "unmeasured", "unmeasured", "FAILED: byte budget NOT MEASURED"),
    ("figure lost, bytes still reclaim", SMALL, "90 90 70", "90 -", (1, false), "unmeasured", "effective", "NOT MEASURED in this pass"),
    ("bytes exactly at their limit", SMALL, "85 85 80", "90 70", (1, true), "ok", "effective", "down to 80%"),
    ("inodes alone do not reclaim for bytes", 60_000_000, "82", "90 90 70", (1, true), "ok", "effective", "down to 80%"),
    ("bytes alone do not reclaim for inodes", SMALL, "90 90 70", "82", (1, true), "ok", "effective", "reclaimed"),
    ("bytes reclaim without an inode figure", SMALL, "90 90 70", "- 50", (1, false), "ok", "effective", "NOT MEASURED in this pass"),
    ("both over, both needed", SMALL, "90 90 70", "90 90 90 70", (2, true), "ok", "effective", "down to 80%"),
    ("both targets missed", SMALL, "90", "90", (2, false), "pressure", "effective", "inodes 90% used after reclaim|FAILED: still 90% used after reclaim"),
    ("bytes missed, no inode figure", SMALL, "90", "-", (2, false), "pressure", "effective", "NOT MEASURED in this pass|FAILED: still 90% used after reclaim"),
];

fn limits(high: Option<u8>, target: Option<u8>) -> Resource {
    let mut r = res();
    r.budget.inode_high_watermark_pct = high;
    r.budget.inode_target_used_pct = target;
    r
}

#[test]
fn a_pass_frees_what_was_over_its_limit() {
    for &(what, total, bytes, inodes, expected, tier, health, part) in CASES {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("src");
        let dirs = [mk_target(&root, "one"), mk_target(&root, "two")];
        let mut r = limits(Some(85), Some(80));
        r.path = Some(tmp.path().display().to_string());
        r.budget.reclaim[0].roots = vec![root.display().to_string()];
        r.budget.reclaim[0].min_idle_minutes = 1;
        let script = tmp.path().join("reaper.sh");
        std::fs::write(&script, reaper_script(&r).unwrap()).unwrap();
        let body = format!(
            "case \" $* \" in *' -i '*) k=i; t=40; all='{inodes}' ;; *) k=b; t={total}; all='{bytes}' ;; esac\n\
             f='{}'/$k; echo x >>\"$f\"; n=$(wc -l <\"$f\")\n\
             v=$(echo \"$all\" | awk -v n=\"$n\" '{{print $(n < NF ? n : NF)}}')\n\
             echo header; echo \"/dev/stub $t 3 60000000 $v% /\"",
            tmp.path().display(),
        );
        let stubs = df_stub(tmp.path(), &body);
        if what.ends_with("du says 0") {
            let du = df_stub(&tmp.path().join("du"), "[ $1 = -sx ]; echo $(($?*2))").join("df");
            std::fs::rename(du, stubs.join("du")).unwrap();
        }
        let (log, ok, json) = run_reaper(&script, &stubs);
        let deleted = dirs.iter().filter(|d| !d.exists()).count();
        assert_eq!((deleted, ok), expected, "{what}: {log}");
        assert_eq!(json["tier"], tier, "{what}: {log}");
        assert_eq!(json["health"], health, "{what}: {log}");
        assert_eq!(json["target_met"], i32::from(expected.1), "{what}: {log}");
        assert!(part.split('|').all(|p| log.contains(p)), "{what}: {log}");
    }
}

#[test]
fn the_target_needs_a_higher_limit() {
    for (high, target) in [(None, 80), (Some(80), 80), (Some(70), 80), (Some(85), 0)] {
        let err = budget_of(&limits(high, Some(target))).unwrap_err();
        assert!(err.contains("inode_target_used_pct"), "{err}");
    }
}
