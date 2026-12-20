//! FJ-036 inode tier: falsification tests for the disk-budget reaper.
//!
//! The reaper was byte-blind. On 2026-12-20 `/mnt/nvme-raid0` sat at 90% bytes
//! and 100% inodes; the byte-only reaper saw "under watermark" or "still over"
//! and never looked at the resource that was actually exhausted. These tests run
//! the generated shell against a real tree with `df` stubbed for BOTH `-k`
//! (bytes) and `-i` (inodes), so each inode branch is driven deterministically.
//!
//! Harness: `tests/common/budget_harness.rs`. The stub's `df -i` answers from a
//! separate sequence (`install_df_stub_full`); an empty sequence is healthy.

#[path = "common/budget_harness.rs"]
mod harness;

use forjar::core::types::{DiskBudget, ReclaimKind, ReclaimRule};
use forjar::resources::disk_budget;
use harness::*;
use std::fs;
use std::path::Path;

/// One reclaim rule over `root/src`, idle floor satisfied by `backdate`.
fn cargo_rule(root: &Path) -> Vec<ReclaimRule> {
    vec![ReclaimRule {
        name: "targets".into(),
        roots: vec![root.join("src").to_string_lossy().into_owned()],
        kind: ReclaimKind::CargoTarget,
        min_idle_minutes: 60,
        max_age: None,
        idle_days: None,
    }]
}

/// Bytes healthy at 40%; inodes walk 90% -> 90% -> 70%. The pass deletes the one
/// idle candidate (inodes drove the trigger), the final re-read reports the
/// inode target met, and the run exits 0.
#[test]
fn inode_only_pressure_reclaims_until_inode_target_met() {
    let root = tmpdir("inode-relief");
    let bin = root.join("bin");
    let t = root.join("src/wt/target");
    mk_cargo_target(&t);
    backdate(&root.join("src"));
    install_df_stub_full(
        &bin,
        &[(40, 900_000_000)],
        40,
        &[("90", 900_000), ("90", 900_000), ("70", 900_000)],
    );
    let res = budget_resource(&root, cargo_rule(&root));
    let r = run_reaper(&res, &bin, &root);
    assert!(
        r.stdout.contains("inodes_used=90%"),
        "start line must print inodes\n{}",
        r.stdout
    );
    assert!(
        !t.exists(),
        "inode pressure must reclaim an idle candidate even with bytes at 40%\n{}",
        r.stdout
    );
    assert_eq!(r.code, 0, "inode target met -> exit 0\n{}", r.stdout);
    assert!(
        r.stdout.contains("tier=ok health=effective"),
        "{}",
        r.stdout
    );
    fs::remove_dir_all(&root).ok();
}

/// Bytes 50% (under the 85% trigger), inodes 90% (over the 85% trigger).
/// The tier is the WORSE of the two: pressure, not ok, with both figures printed.
#[test]
fn bytes_ok_inodes_high_is_pressure() {
    let root = tmpdir("tier-pressure");
    let bin = root.join("bin");
    let t = root.join("src/wt/target");
    mk_cargo_target(&t);
    backdate(&root.join("src"));
    install_df_stub_full(&bin, &[(50, 900_000_000)], 40, &[("90", 900_000)]);
    let res = budget_resource(&root, cargo_rule(&root));
    let r = run_reaper(&res, &bin, &root);
    assert!(
        r.stdout.contains("complete:") && r.stdout.contains("tier=pressure"),
        "inodes over the trigger must make the tier pressure\n{}",
        r.stdout
    );
    assert!(
        r.stdout.contains("inodes_used=90%") && r.stdout.contains("inodes_free=900000"),
        "both inode figures must be logged\n{}",
        r.stdout
    );
    fs::remove_dir_all(&root).ok();
}

/// Both resources under their triggers: no reclaim, tier ok, health idle.
#[test]
fn both_ok_is_idle() {
    let root = tmpdir("both-ok");
    let bin = root.join("bin");
    let t = root.join("src/wt/target");
    mk_cargo_target(&t);
    backdate(&root.join("src"));
    install_df_stub_full(&bin, &[(50, 900_000_000)], 40, &[("30", 900_000)]);
    let res = budget_resource(&root, cargo_rule(&root));
    let r = run_reaper(&res, &bin, &root);
    assert_eq!(r.code, 0, "{}", r.stdout);
    assert!(
        t.exists(),
        "nothing may be reclaimed when both are ok\n{}",
        r.stdout
    );
    assert!(r.stdout.contains("tier=ok health=idle"), "{}", r.stdout);
    fs::remove_dir_all(&root).ok();
}

/// `df -i` returns garbage: NOT MEASURED, exit 2, deletes nothing, and the
/// status heartbeat records nulls for the inode fields rather than a healthy 0.
#[test]
fn unreadable_df_i_fails_closed_exit_2() {
    let root = tmpdir("inode-garbage");
    let bin = root.join("bin");
    let t = root.join("src/wt/target");
    mk_cargo_target(&t);
    backdate(&root.join("src"));
    install_df_stub_full(&bin, &[(50, 900_000_000)], 40, &[("x", 900_000)]);
    let res = budget_resource(&root, cargo_rule(&root));
    let r = run_reaper(&res, &bin, &root);
    assert_eq!(r.code, 2, "unmeasured inodes -> exit 2\n{}", r.stdout);
    assert!(
        t.exists(),
        "unmeasured inodes must delete nothing\n{}",
        r.stdout
    );
    assert!(
        r.stdout.contains("inode budget NOT MEASURED"),
        "{}",
        r.stdout
    );
    let status = fs::read_to_string(root.join("status.json")).unwrap_or_default();
    assert!(
        status.contains("\"inodes_used_pct_after\":null")
            && status.contains("\"tier\":\"unmeasured\""),
        "heartbeat must record the unmeasured inode figure: {status}"
    );
    fs::remove_dir_all(&root).ok();
}

/// Inodes stay over target after the only candidate is gone: the FAILED line
/// names inodes (not bytes), and the run exits 1.
#[test]
fn failed_text_names_the_inode_resource() {
    let root = tmpdir("inode-failed");
    let bin = root.join("bin");
    let t = root.join("src/wt/target");
    mk_cargo_target(&t);
    backdate(&root.join("src"));
    install_df_stub_full(&bin, &[(40, 900_000_000)], 40, &[("90", 900_000)]);
    let res = budget_resource(&root, cargo_rule(&root));
    let r = run_reaper(&res, &bin, &root);
    assert_eq!(r.code, 1, "{}", r.stdout);
    assert!(
        r.stdout.contains("FAILED: inodes target missed"),
        "{}",
        r.stdout
    );
    fs::remove_dir_all(&root).ok();
}

/// Hysteresis for the inode pair is enforced at the type, like the byte pair.
#[test]
fn inode_pair_without_hysteresis_is_rejected() {
    let b = DiskBudget::new("/", 85, 20, 50, "hourly", vec![]).unwrap();
    assert!(b.clone().with_inode_watermarks(85, 85).is_err());
    assert!(b.clone().with_inode_watermarks(85, 90).is_err());
    assert!(b.clone().with_inode_watermarks(0, 0).is_err());
    let ok = b.with_inode_watermarks(85, 80).unwrap();
    assert_eq!(
        (ok.inode_high_watermark_pct, ok.inode_target_used_pct),
        (85, 80)
    );
}

/// The drift query publishes the inode tier too, so `forjar drift` and the
/// reaper cannot disagree about a machine whose inodes are the binding resource.
#[test]
fn drift_query_reads_inodes() {
    let root = tmpdir("drift-inodes");
    let res = budget_resource(&root, vec![]);
    let q = disk_budget::state_query_script(&res);
    assert!(q.contains("df -P -i"), "{q}");
    assert!(q.contains("IUSED") && q.contains("-ge 85"), "{q}");
    fs::remove_dir_all(&root).ok();
}
