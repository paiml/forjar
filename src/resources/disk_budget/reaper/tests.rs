use super::*;
use crate::core::types::{ReclaimKind, DEFAULT_SCHEDULE};

fn budget(rules: Vec<ReclaimRule>) -> DiskBudget {
    DiskBudget::new("/", 85, 20, 50, DEFAULT_SCHEDULE, rules).unwrap()
}

fn rule() -> ReclaimRule {
    ReclaimRule {
        name: "agent-targets".into(),
        roots: vec!["/home/noah/src/*".into()],
        kind: ReclaimKind::CargoTarget,
        min_idle_minutes: 60,
        max_age: None,
        idle_days: None,
    }
}

#[test]
fn triggered_pass_that_misses_target_exits_nonzero() {
    let s = script(&budget(vec![rule()]), "/run/x.json", "budget");
    assert!(
        s.contains(
            r#"[ "$FB_DRY" != "1" ] && [ "$FB_MET_FINAL" != "1" ] && { [ "$FB_TRIGGERED" = "1" ] || fb_bytes_unm; }"#
        ),
        "missing the anti-inertness exit"
    );
    assert!(s.contains("exit 1"));
}

#[test]
fn reclaimed_nothing_under_pressure_is_flagged_inert() {
    let s = script(&budget(vec![rule()]), "/run/x.json", "budget");
    assert!(s.contains("FB_HEALTH=inert"));
    assert!(s.contains(r#"[ "$FB_RECLAIMED" -eq 0 ]"#));
}

#[test]
fn reads_df_before_and_after_each_delete() {
    let s = script(&budget(vec![rule()]), "/run/x.json", "budget");
    // once at start, once per candidate, once at the end
    assert!(
        s.matches("fb_read_df").count() >= 3,
        "must re-read df as it deletes"
    );
}

#[test]
fn stops_as_soon_as_target_is_met() {
    let s = script(&budget(vec![rule()]), "/run/x.json", "budget");
    assert!(s.contains(r#"[ "$FB_USED_PCT" -le "$FB_TARGET_USED" ]"#));
    assert!(s.contains("break"));
}

#[test]
fn honours_the_idle_floor_per_rule() {
    let mut r = rule();
    r.min_idle_minutes = 45;
    let s = script(&budget(vec![r]), "/run/x.json", "budget");
    assert!(s.contains("fb_is_idle \"$cand\" 45"));
}

/// #334: a reaper reached by hand — or by a `sudo`/`ssh` hop that scrubbed
/// the environment — must inspect, not delete.
#[test]
fn deletes_only_on_explicit_opt_in() {
    let s = script(&budget(vec![rule()]), "/run/x.json", "budget");
    let dry = s.find("DRY-RUN would reclaim").expect("dry-run branch");
    let rm = s.find("rm -rf -- \"$cand\"").expect("delete branch");
    assert!(
        dry < rm,
        "dry-run must be the guarded branch, not a fallthrough"
    );
    // The default is DRY. Deleting is an opt-in the environment must grant.
    assert!(s.contains("\nFB_DRY=1\n"), "the default must be dry: {s}");
    assert!(s.contains(r#"if [ "${FORJAR_BUDGET_EXECUTE:-0}" = "1" ]; then FB_DRY=0; fi"#));
    // The documented variable still works, and still wins.
    assert!(s.contains(r#"if [ "${FORJAR_BUDGET_DRY_RUN:-0}" = "1" ]; then FB_DRY=1; fi"#));
    assert!(
        !s.contains(r#"FB_DRY="${FORJAR_BUDGET_DRY_RUN:-0}""#),
        "the fail-dangerous default must be gone"
    );
}

/// The ledger is FREED bytes. A preview that appended to it reported
/// `reclaimed_bytes` > 0 and `health=effective` for deletions that never
/// happened, which is what made a preview and a reclaim byte-identical.
#[test]
fn the_ledger_append_is_inside_the_delete_branch() {
    let s = script(&budget(vec![rule()]), "/run/x.json", "budget");
    let ledger = s
        .find(r#"echo "${sz:-0}" >>"$FB_LEDGER""#)
        .expect("ledger append");
    let close = s
        .find("\n    fi\n  done < \"$FB_CANDS\"")
        .expect("branch end");
    assert!(
        ledger < close,
        "the ledger append must be inside the else branch, not after the fi"
    );
    // The dry branch records what it WOULD free, separately.
    assert!(s.contains(r#"echo "${sz:-0}" >>"$FB_WOULD""#));
}

/// A preview must not stamp a health record for deletions that did not
/// happen: the status file is the heartbeat AND the drift-hashed health.
#[test]
fn a_preview_does_not_write_the_heartbeat_or_fail_the_unit() {
    let s = script(&budget(vec![rule()]), "/run/x.json", "budget");
    assert!(
        s.contains("if [ \"$FB_DRY\" != \"1\" ]; then\ncat >\"$FB_STATUS\""),
        "the status write must be guarded by the mode"
    );
    assert!(
        s.contains(r#"if [ "$FB_DRY" != "1" ] && [ "$FB_MET_FINAL" != "1" ]"#),
        "the anti-inertness exit must exempt a preview"
    );
}

/// A dry run and a reclaim printed identical output. Naming the mode on the
/// start and completion lines is what makes them distinguishable in a log.
#[test]
fn both_log_lines_name_the_mode() {
    let s = script(&budget(vec![rule()]), "/run/x.json", "budget");
    assert!(s.contains(r#"if [ "$FB_DRY" = "1" ]; then FB_MODE=dry-run; else FB_MODE=execute; fi"#));
    assert_eq!(
        s.matches("mode=$FB_MODE").count(),
        2,
        "start and complete must both carry the mode"
    );
    assert!(s.contains("would_reclaim ${FB_WOULD_BYTES} bytes"));
}

#[test]
fn writes_status_json_every_run() {
    let s = script(&budget(vec![rule()]), "/run/budget-root.json", "budget");
    assert!(s.contains("/run/budget-root.json"));
    // No `last_run` epoch: the status file's own mtime IS the heartbeat, so
    // there is no clock arithmetic to keep in sync and no `date` call —
    // which forjar's I8 purification gate rejects as non-deterministic
    // (DET002). state_query reads freshness with `find -mmin` instead.
    assert!(!s.contains("date +%s"), "reaper must not call date");
    for field in [
        "reclaimed_bytes",
        "triggered",
        "target_met",
        "tier",
        "health",
    ] {
        assert!(
            s.contains(&format!("\"{field}\"")),
            "status missing {field}"
        );
    }
}

#[test]
fn target_used_is_derived_from_free_target() {
    // 20% free target => stop at 80% used.
    let s = script(&budget(vec![rule()]), "/run/x.json", "budget");
    assert!(s.contains("FB_TARGET_USED=80"));
    assert!(s.contains("FB_HIGH=85"));
}

#[test]
fn rules_are_emitted_in_declaration_order() {
    let a = ReclaimRule {
        name: "first".into(),
        ..rule()
    };
    let b = ReclaimRule {
        name: "second".into(),
        kind: ReclaimKind::Glob,
        ..rule()
    };
    let s = script(&budget(vec![a, b]), "/run/x.json", "budget");
    assert!(s.find("rule: first").unwrap() < s.find("rule: second").unwrap());
}

#[test]
fn no_rules_still_produces_a_runnable_script() {
    let s = script(&budget(vec![]), "/run/x.json", "budget");
    assert!(s.starts_with("#!/bin/sh"));
    assert!(s.contains("fb_read_df"));
}

#[test]
fn paths_are_shell_quoted() {
    let b = DiskBudget::new("/mnt/a b", 85, 20, 50, "hourly", vec![]).unwrap();
    let s = script(&b, "/run/x.json", "budget");
    assert!(s.contains("'/mnt/a b'"), "path must be quoted");
}

#[test]
fn declares_itself_forjar_managed() {
    let s = script(&budget(vec![]), "/run/x.json", "budget");
    assert!(s.contains("DO NOT EDIT"));
}

/// Run the generated `fb_sum_reach` over `input` with the host awk.
fn sum_reach(input: &str) -> String {
    let s = script(&budget(vec![rule()]), "/run/x.json", "budget");
    let a = s.find("fb_sum_reach() {").expect("fn");
    let f = &s[a..a + s[a..].find("\n}\n").unwrap() + 3];
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("fb-sum-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let inp = dir.join("in");
    std::fs::write(&inp, input).unwrap();
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("{f}\nfb_sum_reach \"$1\""))
        .arg("sh")
        .arg(&inp)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).ok();
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn reach_sum_prints_plain_integer_above_2_pow_31() {
    // mawk prints 4500000000 as 4.5e+09 under `print s+0`; %.0f never does.
    assert_eq!(sum_reach("3000000000\t/a\n1500000000\t/b\n"), "4500000000");
    let s = script(&budget(vec![rule()]), "/run/x.json", "budget");
    assert!(!s.contains("print s+0"), "exponent-form sum survived");
}

#[test]
fn reach_sum_dedupes_paths_and_nested_paths() {
    // /a twice, /a/target nested under it, /b with a space in its path.
    let i = "100\t/a\n100\t/a\n40\t/a/target\n7\t/b c\n";
    assert_eq!(sum_reach(i), "107");
}

#[test]
fn label_keeps_ascii_letters_digits_hyphen_underscore_and_space() {
    assert_eq!(label("agent-targets"), "agent-targets");
    assert_eq!(label("Nightly 2_b"), "Nightly 2_b");
}

#[test]
fn label_replaces_every_other_character_with_a_hyphen() {
    assert_eq!(label("x/y:z"), "x-y-z");
    assert_eq!(label("a\nb#c"), "a-b-c");
    // A non-ASCII letter is outside the kept set: one character becomes one hyphen.
    assert_eq!(label("caf\u{e9}"), "caf-");
}

#[test]
fn label_boundaries_sit_one_code_point_outside_the_kept_ranges() {
    // (kept character at a range edge, the code point just below its range,
    // the code point just above its range)
    for (kept, below, above) in [
        ('0', '/', ':'),
        ('9', '/', ':'),
        ('A', '@', '['),
        ('Z', '@', '['),
        ('a', '`', '{'),
        ('z', '`', '{'),
        ('-', ',', '.'),
        ('_', '^', '`'),
        (' ', '\u{1f}', '!'),
    ] {
        assert_eq!(
            label(&kept.to_string()),
            kept.to_string(),
            "{kept:?} is kept"
        );
        assert_eq!(label(&below.to_string()), "-", "{below:?} is replaced");
        assert_eq!(label(&above.to_string()), "-", "{above:?} is replaced");
    }
}

#[test]
fn a_rule_name_cannot_break_out_of_the_script_comment_or_the_log_line() {
    let r = ReclaimRule {
        name: "nightly\nrm -rf x".into(),
        roots: vec!["/srv/media/*".into()],
        kind: ReclaimKind::CargoTarget,
        min_idle_minutes: 60,
        max_age: None,
        idle_days: None,
    };
    let s = script(&budget(vec![r]), "/run/x.json", "budget");
    assert!(s.contains("# -- rule: nightly-rm -rf x ("), "{s}");
    assert!(s.contains("rule nightly-rm -rf x: scanning"), "{s}");
    assert!(
        !s.contains("\nrm -rf x"),
        "a name newline started a line: {s}"
    );
}
