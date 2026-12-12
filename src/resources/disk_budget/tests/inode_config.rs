//! FS-0992 round 1: the inode budget config and the pass-deadline and
//! signal-handling checks. Split out of tests.rs to keep it under the 500-line cap.

use super::*;

// --- FS-0992: inode budget, pass deadline, signal handling, one work dir ---

fn with_inode_target(pct: u8) -> Resource {
    let mut r = res();
    r.budget.inode_target_pct = Some(pct);
    r
}

#[test]
fn inode_budget_is_off_unless_declared() {
    // Lambda keeps its byte-only behaviour until the infra yaml opts in.
    assert_eq!(budget_of(&res()).unwrap().inode_target_pct, None);
    assert!(apply_script(&res()).contains("FB_INODE_TARGET=''"));
}

#[test]
fn inode_target_is_range_checked() {
    assert!(budget_of(&with_inode_target(101)).is_err());
    assert_eq!(
        budget_of(&with_inode_target(92)).unwrap().inode_target_pct,
        Some(92)
    );
}

#[test]
fn inode_target_key_is_a_known_yaml_field() {
    // The parser rejects keys it does not list in known_fields.rs before any
    // serde mapping runs, so a serde rename alone does not make the key usable.
    let yaml = "resources:\n  b:\n    type: disk_budget\n    budget_inode_target_pct: 92\n";
    let unknown = crate::core::parser::unknown_fields::detect_unknown_fields(yaml).unwrap();
    assert!(
        unknown.is_empty(),
        "budget_inode_target_pct rejected: {unknown:?}"
    );
}

#[test]
fn reaper_reads_inode_usage_and_reports_it_before_and_after() {
    let s = apply_script(&with_inode_target(92));
    assert!(s.contains("df -P -i"), "inode usage must come from df -i");
    assert!(s.contains("inodes_used_pct"));
    assert!(s.contains("inodes_free"));
    assert!(s.contains("FB_INODE_TARGET='92'"));
    assert!(s.contains("inodes_used_pct_before"));
}

#[test]
fn failure_message_names_the_budget_that_failed() {
    let s = apply_script(&with_inode_target(92));
    assert!(s.contains("byte budget target"));
    assert!(s.contains("inode budget target"));
}

#[test]
fn inode_target_adds_no_deletion_targets() {
    // The inode budget only changes WHEN the existing rules run, never WHAT they remove.
    let bytes_only = apply_script(&res());
    let with_inodes = apply_script(&with_inode_target(92));
    assert_eq!(
        bytes_only.matches("rm -rf --").count(),
        with_inodes.matches("rm -rf --").count()
    );
    assert_eq!(
        bytes_only.matches("fb_find_").count(),
        with_inodes.matches("fb_find_").count()
    );
}

#[test]
fn pass_deadline_stays_inside_the_unit_start_timeout() {
    // Read the pass default back out of the rendered script, so the check runs on
    // what the box executes. A const-vs-const assert is flagged by clippy and
    // proves nothing at runtime.
    let s = apply_script(&res());
    let key = "FORJAR_BUDGET_PASS_SECS:-";
    let at = s.find(key).expect("the pass deadline default is rendered") + key.len();
    let digits: String = s[at..].chars().take_while(|c| c.is_ascii_digit()).collect();
    let pass: u64 = digits.parse().expect("a numeric pass deadline default");
    assert_eq!(pass, super::reaper::PASS_DEADLINE_SECS);
    assert!(
        pass < super::units::UNIT_START_TIMEOUT_SECS,
        "the pass must finish itself before systemd kills it"
    );
    assert!(s.contains("FORJAR_BUDGET_PASS_SECS"));
    assert!(super::detect::prelude().contains("FB_DEADLINE"));
}

// Walk clamping (FS-0992 item 7) is EXECUTED in tests/execution.rs
// (`every_finder_returns_by_the_pass_deadline_with_not_measured_and_deletes_nothing`);
// the old string match on the prelude proved nothing about a running walk.

#[test]
fn signals_stop_the_pass_instead_of_resuming_it() {
    // Before: `trap '...' EXIT INT TERM` ran the cleanup and then carried on
    // into the next rule (forjar-disk-budget 2026-12-12 14:30:37 journal).
    let s = apply_script(&res());
    assert!(s.contains("trap 'fb_cleanup; exit 143' TERM"));
    assert!(s.contains("trap 'fb_cleanup' EXIT"));
    assert!(!s.contains("EXIT INT TERM"));
}

#[test]
fn temp_state_lives_in_one_work_dir_not_tmp() {
    let s = apply_script(&res());
    assert!(
        !s.contains("=$(mktemp)"),
        "no bare mktemp: it lands in /tmp (R517)"
    );
    assert!(s.contains("mktemp -d \"${TMPDIR:-/run}/"));
}
