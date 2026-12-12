//! `action` resource kind, slice 2: the guard decision (#1946).
//!
//! An action may run only when every gate in its `depends_on` reads PASS. Fail
//! closed: a gate with no recorded verdict reads as UNMEASURED, and an action
//! with no gate among its dependencies never runs.

use std::collections::{HashMap, HashSet};

use super::gate_run::Outcome;

/// Why an action may not run, or may not stand once it has run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// `depends_on` names no gate at all.
    NoGate,
    /// The first guarding gate, in `depends_on` order, that did not read PASS.
    Blocked { gate: String, outcome: Outcome },
    /// The action's output contains a `GATE ...` verdict line: only a gate may
    /// print one. `line` is the first such line.
    VerdictPrinted { line: String },
    /// The committed script is not byte-for-byte the script generated from the
    /// config.
    Drift,
}

/// Refuse a committed script whose bytes differ from the generated script.
///
/// Compares the two byte slices exactly: no hashing, trimming or normalisation.
pub fn check_committed(generated: &[u8], committed: &[u8]) -> Result<(), Refusal> {
    if generated == committed {
        Ok(())
    } else {
        Err(Refusal::Drift)
    }
}

/// Refuse an action whose output prints a verdict line.
///
/// A line with no hidden character (see [`is_hidden`]) is a verdict line when its
/// first whitespace token is `GATE`. A line that has one is a verdict line when
/// `GATE` appears in one of three readings, each with the hidden characters
/// deleted: the line as written, or the line with its escape sequences removed
/// whole (see [`is_verdict_line`]). Gates fail closed, so a coloured line that only
/// mentions `GATE` is refused on purpose.
pub fn check_output(stdout: &str) -> Result<(), Refusal> {
    match stdout.lines().find(|line| is_verdict_line(line)) {
        Some(line) => Err(Refusal::VerdictPrinted {
            line: line.to_string(),
        }),
        None => Ok(()),
    }
}

/// Whether `line` is a verdict line. See [`check_output`].
///
/// Each extra reading removes whole escape sequences (see [`sequence_end`]). Inside a
/// sequence the skip reading passes over every hidden character, the abort reading
/// only C0 controls; CAN, SUB and ESC end a sequence, and any other character ends it.
fn is_verdict_line(line: &str) -> bool {
    if line.chars().any(is_hidden) {
        visible(line).contains("GATE")
            || visible(&strip_escapes(line, is_hidden)).contains("GATE")
            || visible(&strip_escapes(line, |c| c < ' ')).contains("GATE")
    } else {
        line.split_whitespace().next() == Some("GATE")
    }
}

/// `line` with every hidden character deleted.
fn visible(line: &str) -> String {
    line.chars().filter(|c| !is_hidden(*c)).collect()
}

/// `line` with every escape sequence removed whole, where `skip` names the characters
/// a sequence may pass over. See [`is_verdict_line`].
fn strip_escapes(line: &str, skip: fn(char) -> bool) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < chars.len() {
        match sequence_end(&chars, i, skip) {
            Some(end) => i = end,
            None => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

/// The index just past the sequence that opens at `i`, or `None` if none opens there.
///
/// ESC, intermediates 0x20..=0x2f, then one final 0x30..=0x7e; a final `[` opens a
/// CSI body, a final P X ] ^ _ a string. U+009B opens a CSI body, U+0090, U+0098 and
/// U+009D..=U+009F open a string, and any other C1 control is removed alone.
fn sequence_end(chars: &[char], i: usize, skip: fn(char) -> bool) -> Option<usize> {
    Some(match chars[i] {
        '\u{1b}' => escape_end(chars, i + 1, skip),
        '\u{9b}' => csi_end(chars, i + 1, skip),
        '\u{90}' | '\u{98}' | '\u{9d}' | '\u{9e}' | '\u{9f}' => string_end(chars, i + 1),
        '\u{80}'..='\u{9f}' => i + 1,
        _ => return None,
    })
}

/// Where a sequence body starting at `k` stops: bytes `skip` names and
/// 0x20..=`top` are passed over; a cancelling or other character stops it.
fn body_end(chars: &[char], mut k: usize, skip: fn(char) -> bool, top: char) -> usize {
    while let Some(&c) = chars.get(k) {
        if cancels(c) || !(skip(c) || ('\x20'..=top).contains(&c)) {
            break;
        }
        k += 1;
    }
    k
}

/// The index just past an escape sequence whose ESC is just before `k`.
fn escape_end(chars: &[char], k: usize, skip: fn(char) -> bool) -> usize {
    let end = body_end(chars, k, skip, '\x2f');
    match chars.get(end) {
        Some(&'[') => csi_end(chars, end + 1, skip),
        Some(&('P' | 'X' | ']' | '^' | '_')) => string_end(chars, end + 1),
        Some(&c) if ('\x30'..='\x7e').contains(&c) => end + 1,
        _ => end,
    }
}

/// The index just past a CSI body that starts at `k`: parameter and intermediate
/// bytes are passed over, then one final byte 0x40..=0x7e.
fn csi_end(chars: &[char], k: usize, skip: fn(char) -> bool) -> usize {
    let end = body_end(chars, k, skip, '\x3f');
    match chars.get(end) {
        Some(&c) if ('\x40'..='\x7e').contains(&c) => end + 1,
        _ => end,
    }
}

/// The index just past a control string that starts at `k`: it runs to BEL, to ST
/// (ESC `\` or U+009C) or to the end of the line; CAN, SUB and a bare ESC end it.
fn string_end(chars: &[char], mut k: usize) -> usize {
    while let Some(&c) = chars.get(k) {
        match c {
            '\u{7}' | '\u{9c}' => return k + 1,
            '\u{1b}' if chars.get(k + 1) == Some(&'\\') => return k + 2,
            '\u{18}' | '\u{1a}' | '\u{1b}' => return k,
            _ => k += 1,
        }
    }
    k
}

/// Whether `c` cancels an open sequence: CAN, SUB and ESC.
fn cancels(c: char) -> bool {
    matches!(c, '\u{18}' | '\u{1a}' | '\u{1b}')
}

/// A character a terminal may hide: a BOM, DEL, a C0 control other than tab, a
/// C1 control (U+0080..=U+009F, which includes the 8-bit CSI U+009B), a zero-width
/// character (U+200B..=U+200D, U+2060), or a line or paragraph separator (U+2028,
/// U+2029). ESC, CR and every 7-bit CSI byte are covered by the C0 range.
///
/// Fail closed: every such character is deleted before the `GATE` test, so one
/// placed before or between the letters cannot keep a verdict from being read.
fn is_hidden(c: char) -> bool {
    let c1 = ('\u{80}'..='\u{9f}').contains(&c);
    let zero_width = ('\u{200b}'..='\u{200d}').contains(&c) || c == '\u{2060}';
    let separator = c == '\u{2028}' || c == '\u{2029}';
    c == '\u{feff}' || c == '\u{7f}' || (c < ' ' && c != '\t') || c1 || zero_width || separator
}

/// Decide whether an action with `depends_on` may run. Only entries in `gates`
/// guard it; other dependencies are ignored. `verdicts` holds the outcome each
/// gate read this run; a gate absent from it reads UNMEASURED.
pub fn may_run(
    depends_on: &[String],
    gates: &HashSet<String>,
    verdicts: &HashMap<String, Outcome>,
) -> Result<(), Refusal> {
    let guards: Vec<&String> = depends_on.iter().filter(|d| gates.contains(*d)).collect();
    if guards.is_empty() {
        return Err(Refusal::NoGate);
    }
    for gate in guards {
        let outcome = verdicts.get(gate).copied().unwrap_or(Outcome::Unmeasured);
        if outcome != Outcome::Pass {
            return Err(Refusal::Blocked {
                gate: gate.clone(),
                outcome,
            });
        }
    }
    Ok(())
}
