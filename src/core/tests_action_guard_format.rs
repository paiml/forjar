//! `action` kind: format characters and non-ASCII CSI final bytes in the guard (#2021).
//! Split out of `tests_action_guard.rs` to keep each test file under the line cap.

use super::action_guard::{check_output, Refusal};

const TAIL: &str = " g1 PASS predicate=p left=a op=eq right=b";

/// Whether `check_output` refuses `line` as a verdict line on its own.
fn refuses(line: &str) -> bool {
    check_output(&format!("{line}\n")) == Err(Refusal::VerdictPrinted { line: line.into() })
}

/// Issue #2021: format characters outside the zero-width list. One row per character.
#[test]
fn each_listed_format_character_refuses_before_and_inside_gate() {
    let rows: &[(&str, char)] = &[
        ("LRM U+200E", '\u{200e}'),
        ("RLM U+200F", '\u{200f}'),
        ("LRE U+202A", '\u{202a}'),
        ("RLE U+202B", '\u{202b}'),
        ("PDF U+202C", '\u{202c}'),
        ("LRO U+202D", '\u{202d}'),
        ("RLO U+202E", '\u{202e}'),
        ("LRI U+2066", '\u{2066}'),
        ("RLI U+2067", '\u{2067}'),
        ("FSI U+2068", '\u{2068}'),
        ("PDI U+2069", '\u{2069}'),
    ];
    for &(name, c) in rows {
        assert!(refuses(&format!("{c}GATE{TAIL}")), "before {name}");
        assert!(refuses(&format!("G{c}ATE{TAIL}")), "inside {name}");
    }
    // Control: plain GATE with no hidden character still refuses.
    assert!(refuses(&format!("GATE{TAIL}")));
    // Ordinary non-ASCII text with no GATE still passes.
    assert_eq!(check_output("na\u{ef}ve caf\u{e9} \u{2014} ok\n"), Ok(()));
}

/// Issue #2021: a non-ASCII byte that ends an open CSI is not a final byte, so the
/// shape is unreadable and the line refuses. Decided on the fail-closed rule.
#[test]
fn a_non_ascii_byte_ending_an_open_csi_refuses_when_gate_follows() {
    for end in ['\u{a0}', '\u{e9}'] {
        assert!(refuses(&format!("\x1b[1{end}GATE{TAIL}")), "{end:?}");
    }
    // Control: a complete SGR followed by ordinary non-ASCII text still passes.
    assert_eq!(check_output("\x1b[1m\u{e9}ok\n"), Ok(()));
}
