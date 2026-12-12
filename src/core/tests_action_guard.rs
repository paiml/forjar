//! `action` kind, slice 2: the guard decision (#1946).

use std::collections::{HashMap, HashSet};

use super::action_guard::{check_committed, check_output, may_run, Refusal};
use super::gate_run::Outcome;

fn ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn gates(names: &[&str]) -> HashSet<String> {
    ids(names).into_iter().collect()
}

fn verdicts(pairs: &[(&str, Outcome)]) -> HashMap<String, Outcome> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

#[test]
fn all_gates_pass_lets_the_action_run() {
    let r = may_run(
        &ids(&["g1", "g2"]),
        &gates(&["g1", "g2"]),
        &verdicts(&[("g1", Outcome::Pass), ("g2", Outcome::Pass)]),
    );
    assert_eq!(r, Ok(()));
}

#[test]
fn a_failing_gate_blocks_the_action() {
    let r = may_run(
        &ids(&["g1"]),
        &gates(&["g1"]),
        &verdicts(&[("g1", Outcome::Fail)]),
    );
    assert_eq!(
        r,
        Err(Refusal::Blocked {
            gate: "g1".into(),
            outcome: Outcome::Fail,
        })
    );
}

#[test]
fn an_unmeasured_gate_blocks_the_action() {
    let r = may_run(
        &ids(&["g1"]),
        &gates(&["g1"]),
        &verdicts(&[("g1", Outcome::Unmeasured)]),
    );
    assert_eq!(
        r,
        Err(Refusal::Blocked {
            gate: "g1".into(),
            outcome: Outcome::Unmeasured,
        })
    );
}

#[test]
fn one_fail_among_passes_blocks_the_action() {
    let r = may_run(
        &ids(&["g1", "g2"]),
        &gates(&["g1", "g2"]),
        &verdicts(&[("g1", Outcome::Pass), ("g2", Outcome::Fail)]),
    );
    assert_eq!(
        r,
        Err(Refusal::Blocked {
            gate: "g2".into(),
            outcome: Outcome::Fail,
        })
    );
}

#[test]
fn an_action_with_no_dependencies_is_refused() {
    let r = may_run(&[], &gates(&["g1"]), &verdicts(&[("g1", Outcome::Pass)]));
    assert_eq!(r, Err(Refusal::NoGate));
}

#[test]
fn an_action_guarded_only_by_non_gates_is_refused() {
    let r = may_run(
        &ids(&["p"]),
        &gates(&["g1"]),
        &verdicts(&[("g1", Outcome::Pass)]),
    );
    assert_eq!(r, Err(Refusal::NoGate));
}

#[test]
fn a_gate_with_no_recorded_verdict_reads_unmeasured_and_blocks() {
    let r = may_run(&ids(&["g1"]), &gates(&["g1"]), &verdicts(&[]));
    assert_eq!(
        r,
        Err(Refusal::Blocked {
            gate: "g1".into(),
            outcome: Outcome::Unmeasured,
        })
    );
}

#[test]
fn a_non_gate_dependency_without_a_verdict_is_ignored() {
    let r = may_run(
        &ids(&["p", "g1"]),
        &gates(&["g1"]),
        &verdicts(&[("g1", Outcome::Pass)]),
    );
    assert_eq!(r, Ok(()));
}

#[test]
fn output_without_a_verdict_line_is_allowed() {
    // `GATEWAY` and a mid-line `GATE` are not verdict lines.
    let out = "built ok\nGATEWAY up\necho GATE PASS\n";
    assert_eq!(check_output(out), Ok(()));
}

#[test]
fn a_verdict_line_in_the_output_refuses_the_action() {
    let line = "GATE g1 PASS predicate=p left=a op=eq right=b";
    assert_eq!(
        check_output(&format!("{line}\n")),
        Err(Refusal::VerdictPrinted { line: line.into() })
    );
}

#[test]
fn a_verdict_line_after_other_output_still_refuses() {
    let line = "GATE g1 FAIL predicate=p left=a op=eq right=b";
    let out = format!("building\nlinking\n{line}\n");
    assert_eq!(
        check_output(&out),
        Err(Refusal::VerdictPrinted { line: line.into() })
    );
}

#[test]
fn a_bom_before_the_verdict_token_still_refuses() {
    let line = "\u{feff}GATE g1 PASS predicate=p left=a op=eq right=b";
    assert_eq!(
        check_output(&format!("{line}\n")),
        Err(Refusal::VerdictPrinted { line: line.into() })
    );
}

#[test]
fn a_carriage_return_before_the_verdict_token_still_refuses() {
    let line = "\rGATE g1 PASS predicate=p left=a op=eq right=b";
    assert_eq!(
        check_output(&format!("{line}\n")),
        Err(Refusal::VerdictPrinted { line: line.into() })
    );
}

#[test]
fn an_ansi_sgr_before_the_verdict_token_still_refuses() {
    let line = "\x1b[1;32mGATE g1 PASS predicate=p left=a op=eq right=b\x1b[0m";
    assert_eq!(
        check_output(&format!("{line}\n")),
        Err(Refusal::VerdictPrinted { line: line.into() })
    );
}

#[test]
fn stacked_prefixes_before_the_verdict_token_still_refuse() {
    let line = "\u{feff}\r\x1b[31m\x1b[1mGATE g1 FAIL predicate=p left=a op=eq right=b";
    assert_eq!(
        check_output(&format!("{line}\n")),
        Err(Refusal::VerdictPrinted { line: line.into() })
    );
}

#[test]
fn plain_gatex_or_a_later_gate_stays_allowed() {
    let out = "GATEX g1 PASS\nsome GATE later\necho GATE PASS\n";
    assert_eq!(check_output(out), Ok(()));
}

#[test]
fn every_hidden_prefix_sequence_before_the_verdict_token_refuses() {
    // All 155 sequences of 1 to 3 pieces drawn from five hidden-prefix pieces. `ESC [`
    // is left out: `ESC [ G` is a whole CSI, so a terminal shows `ATE`, not a verdict.
    const PIECES: [&str; 5] = ["\u{feff}", "\r", "\x1b", "\x1b[1m", "x\r"];
    let verdict = "GATE g1 PASS predicate=p left=a op=eq right=b";
    let mut count = 0;
    for len in 1..=3u32 {
        for code in 0..PIECES.len().pow(len) {
            let mut line = String::new();
            let mut rest = code;
            for _ in 0..len {
                line.push_str(PIECES[rest % PIECES.len()]);
                rest /= PIECES.len();
            }
            line.push_str(verdict);
            assert_eq!(
                check_output(&format!("{line}\n")),
                Err(Refusal::VerdictPrinted { line: line.clone() }),
                "{line:?}"
            );
            count += 1;
        }
    }
    assert_eq!(count, 155);
}

#[test]
fn a_control_byte_line_without_gate_stays_allowed() {
    assert_eq!(check_output("\x1b[1mhello\n"), Ok(()));
}

#[test]
fn lone_escapes_refuse_and_a_lone_bom_does_not_panic() {
    assert_eq!(
        check_output("\x1b\n\x1b[\n\u{feff}\n"),
        Err(Refusal::VerdictPrinted {
            line: "\x1b".into()
        })
    );
    assert!(refuses("\x1b"));
    assert!(refuses("\x1b["));
    assert_eq!(check_output("\u{feff}"), Ok(()));
}

#[test]
fn a_double_escape_before_gatex_refuses_by_design() {
    // The hidden bytes are deleted, leaving `GATEX`, which contains `GATE`.
    let line = "\x1b\x1bGATEX g1 PASS";
    assert_eq!(
        check_output(&format!("{line}\n")),
        Err(Refusal::VerdictPrinted { line: line.into() })
    );
}

#[test]
fn stray_escapes_before_the_verdict_token_still_refuse() {
    // A lone ESC, or `ESC [` with no final byte, is dropped by a terminal.
    for line in [
        "\x1b\x1b[1mGATE g1 PASS predicate=p left=a op=eq right=b",
        "\x1b[\x1b[1mGATE g1 PASS predicate=p left=a op=eq right=b",
        "\x1b[1\x1b[1mGATE g1 PASS predicate=p left=a op=eq right=b",
        "\x1b[!1mGATE g1 PASS predicate=p left=a op=eq right=b",
    ] {
        assert_eq!(
            check_output(&format!("{line}\n")),
            Err(Refusal::VerdictPrinted { line: line.into() }),
            "{line:?}"
        );
    }
}

/// Whether `check_output` refuses `line` as a verdict line on its own.
fn refuses(line: &str) -> bool {
    check_output(&format!("{line}\n")) == Err(Refusal::VerdictPrinted { line: line.into() })
}

#[test]
fn every_c0_control_except_tab_is_hidden() {
    // LF (0x0a) is left out: it ends the line, so `GA\nTE ...` is two lines and
    // neither is a verdict line on origin/main.
    for b in (0x00u8..=0x1f).filter(|&b| b != 0x09 && b != 0x0a) {
        let line = format!("GA{}TE g1 PASS predicate=p left=a op=eq right=b", b as char);
        assert!(refuses(&line), "byte {b:#04x} must be hidden: {line:?}");
    }
}

#[test]
fn tab_is_visible_whitespace_and_not_hidden() {
    assert_eq!(
        check_output("GA\tTE g1 PASS predicate=p left=a op=eq right=b\n"),
        Ok(())
    );
    assert_eq!(
        check_output("a\tGATE g1 PASS predicate=p left=a op=eq right=b\n"),
        Ok(())
    );
}

#[test]
fn a_hidden_byte_inside_the_word_is_deleted_before_the_gate_search() {
    assert!(refuses("G\x07ATE g1 PASS predicate=p left=a op=eq right=b"));
    assert!(refuses(
        "GAT\u{feff}E g1 PASS predicate=p left=a op=eq right=b"
    ));
}

#[test]
fn hidden_bytes_without_gate_and_plain_gatex_stay_allowed() {
    assert_eq!(check_output("\x7fhello\n"), Ok(()));
    assert_eq!(check_output("\x07bell\n"), Ok(()));
    assert_eq!(check_output("GATEX g1\n"), Ok(()));
}

#[test]
fn a_whole_csi_splitting_the_gate_word_refuses() {
    assert!(refuses(
        "GA\x1b[0mTE g1 PASS predicate=p left=a op=eq right=b"
    ));
    assert!(refuses(
        "G\x1b[1;31mA\x1b[0mTE g1 PASS predicate=p left=a op=eq right=b"
    ));
}

#[test]
fn a_whole_csi_after_the_gate_word_refuses() {
    assert!(refuses(
        "GATE\x1b[0m g1 PASS predicate=p left=a op=eq right=b"
    ));
}

#[test]
fn a_private_parameter_csi_splitting_the_gate_word_refuses() {
    assert!(refuses(
        "GA\x1b[?25lTE g1 PASS predicate=p left=a op=eq right=b"
    ));
}

#[test]
fn an_esc_inside_an_open_csi_refuses() {
    // An ESC before the final byte is not a CSI shape, so the line is refused.
    assert!(refuses(
        "GA\x1b[1\x1b[0mTE g1 PASS predicate=p left=a op=eq right=b"
    ));
}

#[test]
fn an_odd_csi_inside_the_word_does_not_panic() {
    let _ = check_output("GAT\x1b[31E g1\n");
}

#[test]
fn a_csi_truncated_at_the_end_of_a_line_refuses() {
    assert!(refuses("GATE\x1b[31"));
    assert!(refuses("GA\x1b[31"));
}

#[test]
fn a_csi_without_gate_stays_allowed() {
    assert_eq!(check_output("hello \x1b[0m world\n"), Ok(()));
    assert_eq!(check_output("\x1b[1m hello\n"), Ok(()));
}

#[test]
fn a_csi_before_gatex_refuses_because_the_word_still_holds_gate() {
    assert!(refuses("\x1b[1mGATEX g1"));
}

#[test]
fn a_committed_script_equal_to_the_generated_bytes_is_allowed() {
    assert_eq!(check_committed(b"echo a\n", b"echo a\n"), Ok(()));
}

#[test]
fn a_committed_script_with_different_bytes_is_drift() {
    assert_eq!(
        check_committed(b"echo a\n", b"echo b\n"),
        Err(Refusal::Drift)
    );
}

#[test]
fn a_committed_script_missing_its_trailing_newline_is_drift() {
    assert_eq!(check_committed(b"echo a\n", b"echo a"), Err(Refusal::Drift));
}

#[test]
fn an_empty_committed_script_against_a_generated_one_is_drift() {
    assert_eq!(check_committed(b"echo a\n", b""), Err(Refusal::Drift));
}

#[test]
fn two_empty_scripts_are_equal() {
    assert_eq!(check_committed(b"", b""), Ok(()));
}

#[test]
fn a_crlf_committed_script_against_an_lf_one_is_drift() {
    assert_eq!(
        check_committed(b"echo a\n", b"echo a\r\n"),
        Err(Refusal::Drift)
    );
}

const TAIL: &str = " g1 PASS predicate=p left=a op=eq right=b";

#[test]
fn hidden_and_non_ascii_characters_inside_gate_refuse() {
    // Fail closed: all but tab and U+0020..=U+007E is deleted, so `G€ATE` reads as `GATE`.
    let all =
        "\u{80}\u{85}\u{9b}\u{9f}\u{ad}\u{34f}\u{61c}\u{115f}\u{1160}\u{17b4}\u{17b5}\u{180b}\
        \u{180d}\u{180e}\u{200b}\u{200c}\u{200d}\u{200e}\u{200f}\u{2028}\u{2029}\u{2060}\u{2061}\
        \u{2064}\u{202a}\u{202e}\u{2066}\u{206f}\u{fe00}\u{fe0f}\u{feff}\u{e0001}\u{e0020}\u{e007f}\
        \u{e0100}\u{3164}\u{20ac}";
    for c in all.chars() {
        assert!(refuses(&format!("{c}GATE{TAIL}")), "{c:?}");
        assert!(refuses(&format!("G{c}ATE{TAIL}")), "{c:?}");
        assert!(refuses(&format!("GA{c}TE{TAIL}")), "{c:?}");
    }
    assert_eq!(check_output("caf\u{e9} ok\n"), Ok(()));
}

#[test]
fn escapes_and_hidden_bytes_splitting_the_word_refuse_unless_cancelled() {
    let cases: &[(&str, bool)] = &[
        ("\u{202e}ETAG\u{202c}", true),
        ("\u{2066}ETAG\u{2069}", true),
        ("GA\x1bP\x07X\x1b\\TE", true),
        ("GA\x1b^\x07X\x1b\\TE", true),
        ("GA\x1b_\x07Q\x1b\\TE", true),
        ("GA\u{98}\x07X\u{9c}TE", true),
        ("\x1b]0;t\x07ok", false),
        (" GATE", true),
        ("G\x7fATE", true),
        ("GA\x1b7TE", true),
        ("GA\x1b(BTE", true),
        ("GA\x1b\\TE", true),
        ("GA\x1b]0;x\x07TE", true),
        ("GA\u{9d}0;x\u{9c}TE", true),
        ("GA\x1b[\u{200b}TE", true),
        ("GA\x1b[\u{feff}0mTE", true),
        ("GA\x1b[0\x18mTE", true),
        ("GA\u{9b}0mTE", true),
        ("GA\x1b[0\x07mTE", true),
        ("GA\u{9b}0\u{07}mTE", true),
        ("GA\x1b\x07[0mTE", true),
        ("GA\x07 then TE, no escape and no CSI", false),
        ("GA\x1b]0\x18TE", true),
        ("GA\x1b]0;", true),
    ];
    for &(prefix, want) in cases {
        assert_eq!(refuses(&format!("{prefix}{TAIL}")), want, "{prefix:?}");
    }
    // Every C1 character refuses its line, wherever it sits, even in a sequence that would end.
    for c in ['\u{90}', '\u{98}', '\u{9b}', '\u{9d}', '\u{9e}', '\u{9f}'] {
        let line = format!("GA\u{90}{c}0;x\x07TE{TAIL}\u{9c}");
        assert!(refuses(&line), "{c:?}");
    }
}

#[test]
fn a_csi_cut_off_by_a_line_feed_refuses_that_line() {
    // No allowed sequence spans a line feed: the first line is refused, not read on.
    let out = format!("\x1b[0\nm\x1b[0\nmGATE{TAIL}\n");
    assert_eq!(
        check_output(&out),
        Err(Refusal::VerdictPrinted {
            line: "\x1b[0".into()
        })
    );
}

#[test]
fn every_shape_outside_csi_and_osc_refuses() {
    // One row per refused class. Each input is a line a terminal could show GATE from.
    let rows: &[(&str, &str)] = &[
        (
            "ESC then intermediate then bracket",
            "GA\x1b([TE g1 PASS predicate=p left=a op=eq right=b",
        ),
        (
            "ESC then intermediate then DCS",
            "GA\x1b(PTE g1 PASS predicate=p left=a op=eq right=b\x1b\\",
        ),
        (
            "DCS",
            "GA\x1bPqTE g1 PASS predicate=p left=a op=eq right=b\x1b\\",
        ),
        (
            "PM",
            "GA\x1b^qTE g1 PASS predicate=p left=a op=eq right=b\x1b\\",
        ),
        (
            "APC",
            "GA\x1b_qTE g1 PASS predicate=p left=a op=eq right=b\x1b\\",
        ),
        (
            "SOS",
            "GA\x1bXqTE g1 PASS predicate=p left=a op=eq right=b\x1b\\",
        ),
        (
            "C1 introducer inside an OSC",
            "GA\x1b]0;\u{9b}TE g1 PASS predicate=p left=a op=eq right=b\x07",
        ),
        (
            "RLO shows ETAG as GATE",
            "\u{202e}ETAG g1 PASS predicate=p left=a op=eq right=b",
        ),
        (
            "bare ESC at end of line",
            "GATE g1 PASS predicate=p left=a op=eq right=b\x1b",
        ),
        (
            "ESC 7",
            "GA\x1b7TE g1 PASS predicate=p left=a op=eq right=b",
        ),
        (
            "unterminated CSI",
            "GATE g1 PASS predicate=p left=a op=eq right=b\x1b[1;3",
        ),
        (
            "unterminated OSC eats the verdict",
            "GA\x1b]0; g1 PASS predicate=p left=a op=eq right=b",
        ),
        (
            "CAN inside CSI",
            "GA\x1b[0\x18mTE g1 PASS predicate=p left=a op=eq right=b",
        ),
        (
            "C1 outside a sequence",
            "GA\u{85}TE g1 PASS predicate=p left=a op=eq right=b",
        ),
    ];
    for (name, line) in rows {
        assert!(refuses(line), "{name}: {line:?}");
    }
}

#[test]
fn plain_text_csi_colour_and_osc_titles_pass() {
    let rows: &[(&str, &str)] = &[
        ("plain text", "build ok\nGATEWAY up\n"),
        ("CSI colour", "\x1b[1;32mbuilt\x1b[0m ok\n"),
        ("OSC title ended by BEL", "\x1b]0;my title\x07ok\n"),
        ("OSC title ended by ST", "\x1b]0;my title\x1b\\ok\n"),
    ];
    for (name, out) in rows {
        assert_eq!(check_output(out), Ok(()), "{name}");
    }
}
