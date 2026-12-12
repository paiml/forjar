//! Byte-budget fail-closed, heartbeat side (paiml/forjar#2064): for each unmeasured
//! `df -P -k` row the heartbeat JSON still parses, every figure the row cannot
//! measure is null, the exit is 1, and nothing is deleted.

use super::exec_unmeasured::{df_stub, run_reaper, script_over, HEADER};
use super::execution::mk_target;

/// Each `df` line is printed on every read, so before and after carry the same figure.
/// Expected per row, in heartbeat order: used before, used after, free GB before,
/// free GB after (`None` is null). Free bytes of 3687 KB are a valid integer: 0 GB.
#[test]
fn unmeasured_rows_write_a_valid_heartbeat_with_null_figures() {
    let n: Option<u64> = None;
    let zero: Option<u64> = Some(0);
    let rows: [(&str, &str, [Option<u64>; 4]); 4] = [
        ("dash", "/dev/stub - - - - /", [n, n, n, n]),
        ("empty", "", [n, n, n, n]),
        ("abc", "/dev/stub 4096 abc 3687 abc /", [n, n, zero, zero]),
        // btrfs reports `-` in the Capacity column while the sizes are real.
        (
            "btrfs dash use-percent",
            "/dev/stub 4096 409 3687 - /",
            [n, n, zero, zero],
        ),
    ];
    let keys = [
        "used_pct_before",
        "used_pct_after",
        "free_gb_before",
        "free_gb_after",
    ];
    for (case, line, want) in rows {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("src");
        let dead = mk_target(&root, "dead");
        let script = script_over(tmp.path(), &[("fixture", &root)]);
        let dfdir = df_stub(tmp.path(), &format!("{HEADER}\necho '{line}'"));
        let (log, ok, json) = run_reaper(&script, &dfdir);
        assert!(!ok, "{case}: must exit 1: {log}");
        assert!(log.contains("byte budget NOT MEASURED"), "{case}: {log}");
        assert!(dead.exists(), "{case}: must delete nothing: {log}");
        assert_eq!(json["tier"], "unmeasured", "{case}: {json}");
        assert_eq!(json["target_met"], 0, "{case}: {json}");
        for (key, expected) in keys.into_iter().zip(want) {
            match expected {
                Some(v) => assert_eq!(json[key].as_u64(), Some(v), "{case}: {key}: {json}"),
                None => assert!(json[key].is_null(), "{case}: {key} must be null: {json}"),
            }
        }
    }
}
