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

/// Refuse an action whose output prints a verdict line, judged under each reading
/// of [`render`]. Gates fail closed: a coloured line that only mentions `GATE` is
/// refused on purpose.
pub fn check_output(stdout: &str) -> Result<(), Refusal> {
    let lines: Vec<&str> = stdout.split('\n').collect();
    let (hidden, below): (fn(char) -> bool, fn(char) -> bool) = (is_hidden, |c| c < ' ');
    for skip in [None, Some(hidden), Some(below)] {
        for glue in [false, true] {
            if let Some(r) = render(stdout, skip, glue).iter().find(|r| verdict(r)) {
                let line = lines[r.first..=r.last].join("\n");
                return Err(Refusal::VerdictPrinted { line });
            }
        }
    }
    Ok(())
}

/// A rendered line: the physical lines it spans (`first..=last`), its text with
/// sequences removed, and whether a hidden byte or a sequence touched it.
struct Rendered {
    first: usize,
    last: usize,
    text: String,
    hidden: bool,
}

/// A line a sequence or hidden byte touched is read by containment, so `GATEX` after
/// a sequence still refuses; any other line by its first token.
fn verdict(r: &Rendered) -> bool {
    match r.hidden {
        true => visible(&r.text).contains("GATE"),
        false => r.text.split_whitespace().next() == Some("GATE"),
    }
}

/// Render `stdout` as a terminal shows it, under one reading: `skip` names the hidden
/// bytes a sequence passes over (`None`: no sequence is removed). The escape state
/// carries across a line feed; a line feed inside a sequence ends the rendered line,
/// unless `glue` drops it.
fn render(stdout: &str, skip: Option<fn(char) -> bool>, glue: bool) -> Vec<Rendered> {
    let chars: Vec<char> = stdout.chars().collect();
    let mut out = Vec::new();
    let mut cur = Rendered {
        first: 0,
        last: 0,
        text: String::new(),
        hidden: false,
    };
    let mut i = 0;
    while i < chars.len() {
        let end = skip.and_then(|s| sequence_end(&chars, i, s));
        let (seq, start) = (end.is_some(), cur.last);
        for &c in &chars[i..end.unwrap_or(i + 1)] {
            match c {
                '\n' if seq && glue => cur.last += 1,
                '\n' => {
                    let first = if seq { start } else { cur.last + 1 };
                    let next = Rendered {
                        first,
                        last: cur.last + 1,
                        text: String::new(),
                        hidden: seq,
                    };
                    out.push(std::mem::replace(&mut cur, next));
                }
                _ if seq => cur.hidden = true,
                _ => {
                    cur.hidden |= is_hidden(c);
                    cur.text.push(c);
                }
            }
        }
        i = end.unwrap_or(i + 1);
    }
    out.push(cur);
    out
}

/// `line` with every hidden character deleted.
fn visible(line: &str) -> String {
    line.chars().filter(|c| !is_hidden(*c)).collect()
}

/// The index just past the sequence that opens at `i`, or `None` if none opens there.
/// ESC, intermediates 0x20..=0x2f, one final 0x30..=0x7e; final `[` opens a CSI body,
/// final P X ] ^ _ a string. U+009B opens a CSI body; U+0090, U+0098, U+009D..=U+009F
/// open a string; any other C1 control is removed alone.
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

/// The index just past a CSI body starting at `k`: then one final byte 0x40..=0x7e.
fn csi_end(chars: &[char], k: usize, skip: fn(char) -> bool) -> usize {
    let end = body_end(chars, k, skip, '\x3f');
    match chars.get(end) {
        Some(&c) if ('\x40'..='\x7e').contains(&c) => end + 1,
        _ => end,
    }
}

/// The index just past a control string that starts at `k`: it runs to BEL, to ST
/// (ESC `\` or U+009C) or to the end of the line; CAN, SUB, a bare ESC and a line
/// feed end it, and the line feed is left for the caller.
fn string_end(chars: &[char], mut k: usize) -> usize {
    while let Some(&c) = chars.get(k) {
        match c {
            '\u{7}' | '\u{9c}' => return k + 1,
            '\u{1b}' if chars.get(k + 1) == Some(&'\\') => return k + 2,
            '\u{18}' | '\u{1a}' | '\u{1b}' | '\n' => return k,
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
