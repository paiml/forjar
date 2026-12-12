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
    // All 258 sequences of 1 to 3 pieces drawn from six hidden-prefix pieces.
    const PIECES: [&str; 6] = ["\u{feff}", "\r", "\x1b", "\x1b[", "\x1b[1m", "x\r"];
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
    assert_eq!(count, 258);
}

#[test]
fn a_control_byte_line_without_gate_stays_allowed() {
    assert_eq!(check_output("\x1b[1mhello\n"), Ok(()));
}

#[test]
fn lone_escapes_and_a_lone_bom_do_not_panic() {
    assert_eq!(check_output("\x1b\n\x1b[\n\u{feff}\n"), Ok(()));
    assert_eq!(check_output("\x1b"), Ok(()));
    assert_eq!(check_output("\x1b["), Ok(()));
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
fn del_is_hidden_so_a_gate_word_around_it_refuses() {
    assert!(refuses("GA\x7fTE g1 PASS predicate=p left=a op=eq right=b"));
    assert!(refuses("\x7fGATE g1 PASS predicate=p left=a op=eq right=b"));
}

#[test]
fn every_c0_control_except_tab_is_hidden() {
    // LF (0x0a) is left out: it ends the line, so `GA\nTE ...` is two lines and
    // neither is a verdict line on origin/main.
    for b in (0x00u8..=0x1f).filter(|&b| b != 0x09 && b != 0x0a) {
        let line = format!("GA{}TE g1 PASS predicate=p left=a op=eq right=b", b as char);
        assert!(refuses(&line), "byte {b:#04x} must be hidden: {line:?}");
    }
    for b in [0x01u8, 0x1f] {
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
fn a_csi_broken_off_before_its_final_byte_is_read_as_input() {
    // ESC cancels the open sequence, so the second CSI is the one removed whole.
    assert!(refuses(
        "GA\x1b[1\x1b[0mTE g1 PASS predicate=p left=a op=eq right=b"
    ));
}

#[test]
fn an_odd_csi_inside_the_word_does_not_panic() {
    let _ = check_output("GAT\x1b[31E g1\n");
}

#[test]
fn a_csi_truncated_at_the_end_of_a_line_is_removed_to_its_end() {
    assert!(refuses("GATE\x1b[31"));
    assert_eq!(check_output("GA\x1b[31\n"), Ok(()));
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
fn a_del_between_the_letters_refuses() {
    // Mutant: dropping the DEL arm of `is_hidden`.
    assert!(refuses(&format!("G\x7fATE{TAIL}")));
}

#[test]
fn the_c0_range_edges_nul_and_unit_separator_refuse() {
    // Mutant: narrowing the C0 range at either end.
    for b in ['\u{0}', '\u{1f}'] {
        assert!(refuses(&format!("G{b}ATE{TAIL}")), "{b:?}");
    }
}

#[test]
fn a_tab_is_not_hidden_so_a_tab_led_line_stays_allowed() {
    // Mutant: dropping the tab exemption. A tab is visible whitespace, so a line
    // with no other hidden byte reads by its first token, as a space would.
    assert_eq!(check_output(&format!("name\tGATE{TAIL}\n")), Ok(()));
    assert_eq!(check_output(&format!("name GATE{TAIL}\n")), Ok(()));
}

#[test]
fn a_hidden_byte_is_deleted_so_it_cannot_split_the_word() {
    // Mutant: removing the deletion step (`visible`) from both readings.
    assert!(refuses(&format!("G\x07ATE{TAIL}")));
}

#[test]
fn c1_controls_before_or_inside_the_word_refuse() {
    for c in ['\u{80}', '\u{85}', '\u{9b}', '\u{9f}'] {
        assert!(refuses(&format!("{c}GATE{TAIL}")), "{c:?}");
        assert!(refuses(&format!("GA{c}TE{TAIL}")), "{c:?}");
    }
}

#[test]
fn an_eight_bit_csi_splitting_the_word_refuses() {
    assert!(refuses(&format!("GA\u{9b}0mTE{TAIL}")));
}

#[test]
fn zero_width_and_separator_characters_before_or_inside_the_word_refuse() {
    for c in [
        '\u{200b}', '\u{200c}', '\u{200d}', '\u{2060}', '\u{2028}', '\u{2029}',
    ] {
        assert!(refuses(&format!("{c}GATE{TAIL}")), "{c:?}");
        assert!(refuses(&format!("GA{c}TE{TAIL}")), "{c:?}");
    }
}

#[test]
fn a_hidden_byte_inside_a_csi_or_before_its_bracket_refuses() {
    // A terminal executes a C0 control inside a CSI and the sequence goes on, so
    // each row's sequence is removed whole and the word reads GATE (true = refused).
    // The last two rows are controls. A plain verdict line is refused. A line with
    // no ESC and no CSI, GA then BEL then TE in prose, is allowed as before: the
    // BEL is deleted and the text reads "GA then TE", which has no GATE.
    let cases: [(&str, bool); 5] = [
        (
            "GA\x1b[0\x07mTE g1 PASS predicate=p left=a op=eq right=b",
            true,
        ),
        (
            "GA\u{9b}0\u{07}mTE g1 PASS predicate=p left=a op=eq right=b",
            true,
        ),
        (
            "GA\x1b\x07[0mTE g1 PASS predicate=p left=a op=eq right=b",
            true,
        ),
        ("GATE g1 PASS predicate=p left=a op=eq right=b", true),
        ("GA\x07 then TE, no escape and no CSI", false),
    ];
    for (line, want) in cases {
        assert_eq!(refuses(line), want, "{line:?}");
    }
}

#[test]
fn every_escape_form_splitting_the_gate_word_is_refused_unless_cancelled() {
    // Each row is a prefix and whether `prefix + TAIL` must be refused. ESC 7, ESC ( B
    // and ESC \ are two-byte or three-byte sequences; ESC ] is an OSC string ended by
    // BEL; the 8-bit OSC ends at U+009C. A ZWSP inside a CSI ends the CSI before the
    // ZWSP (the abort reading), leaving `GATE`. A BOM inside a CSI is passed over (the
    // skip reading). CAN cancels the open CSI, so a terminal prints `GAmTE`, which is
    // not a verdict: the row pins CAN as a cancel, not a skip.
    let cases: [(&str, bool); 9] = [
        ("GA\x1b7TE", true),
        ("GA\x1b(BTE", true),
        ("GA\x1b\\TE", true),
        ("GA\x1b]0;x\x07TE", true),
        ("GA\u{9d}0;x\u{9c}TE", true),
        ("GA\x1b[\u{200b}TE", true),
        ("GA\x1b[\u{feff}0mTE", true),
        ("GA\x1b[0\x18mTE", false),
        ("GATE", true),
    ];
    for (prefix, want) in cases {
        let line = format!("{prefix}{TAIL}");
        assert_eq!(refuses(&line), want, "{line:?}");
    }
}
