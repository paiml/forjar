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
/// `GATE` appears in either reading, each with the hidden characters deleted: the
/// line as written, or the line with every complete CSI sequence removed whole
/// first. Gates fail closed, so a coloured line that only mentions `GATE` is
/// refused on purpose.
pub fn check_output(stdout: &str) -> Result<(), Refusal> {
    match stdout.lines().find(|line| is_verdict_line(line)) {
        Some(line) => Err(Refusal::VerdictPrinted {
            line: line.to_string(),
        }),
        None => Ok(()),
    }
}

/// Whether `line` is a verdict line. See [`check_output`].
fn is_verdict_line(line: &str) -> bool {
    if line.chars().any(is_hidden) {
        visible(line).contains("GATE") || visible(&strip_csi(line)).contains("GATE")
    } else {
        line.split_whitespace().next() == Some("GATE")
    }
}

/// `line` with every hidden character deleted.
fn visible(line: &str) -> String {
    line.chars().filter(|c| !is_hidden(*c)).collect()
}

/// `line` with every CSI sequence removed whole: ESC `[` or the 8-bit CSI U+009B,
/// then parameter bytes 0x30..=0x3f, intermediate bytes 0x20..=0x2f, and one final
/// byte 0x40..=0x7e. A hidden character inside the sequence, or between ESC and `[`,
/// is skipped and the sequence goes on: a terminal executes a C0 control there and
/// the sequence continues. ESC, CAN and SUB end the sequence instead, since a
/// terminal cancels the open sequence on them, and they are read as ordinary input.
/// A sequence cut off by the end of the line is removed to the end of the line.
/// Any other character ends the sequence before itself, and it is read as ordinary
/// input.
fn strip_csi(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < chars.len() {
        match csi_end(&chars, i) {
            Some(end) => i = end,
            None => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

/// The index just past the CSI sequence that opens at `i`, or `None` if no CSI
/// opens there. See [`strip_csi`].
fn csi_end(chars: &[char], i: usize) -> Option<usize> {
    let body = match chars[i] {
        '\u{9b}' => i + 1,
        '\u{1b}' => {
            let bracket = skip_hidden(chars, i + 1);
            if chars.get(bracket) != Some(&'[') {
                return None;
            }
            bracket + 1
        }
        _ => return None,
    };
    Some(csi_body_end(chars, body))
}

/// The index just past a CSI body that starts at `k`: hidden, parameter and
/// intermediate characters are skipped, then one final byte is consumed. A
/// cancelling character or any other character ends the body before itself.
fn csi_body_end(chars: &[char], mut k: usize) -> usize {
    while let Some(&c) = chars.get(k) {
        if cancels_csi(c) {
            return k;
        }
        if is_hidden(c) || ('\x20'..='\x3f').contains(&c) {
            k += 1;
        } else if ('\x40'..='\x7e').contains(&c) {
            return k + 1;
        } else {
            return k;
        }
    }
    k
}

/// The first index at or after `k` that is neither hidden nor a cancelling
/// character. Used to skip the hidden bytes between ESC and `[`.
fn skip_hidden(chars: &[char], mut k: usize) -> usize {
    while k < chars.len() && is_hidden(chars[k]) && !cancels_csi(chars[k]) {
        k += 1;
    }
    k
}

/// Whether `c` cancels an open CSI sequence: CAN, SUB and ESC.
fn cancels_csi(c: char) -> bool {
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
