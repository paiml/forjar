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
    /// print one. `line` is the first such verdict, joined across any line feed.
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

/// Refuse output with a verdict line under each reading of [`render`]; fail closed.
pub fn check_output(stdout: &str) -> Result<(), Refusal> {
    let lines: Vec<&str> = stdout.split('\n').collect();
    let (dropped, below): (fn(char) -> bool, fn(char) -> bool) = (|c| !kept(c), |c| c < ' ');
    for skip in [None, Some(dropped), Some(below)] {
        for glue in [false, true] {
            if let Some(r) = render(stdout, skip, glue).iter().find(|r| verdict(r)) {
                let line = lines[r.first..=r.last].join("\n");
                return Err(Refusal::VerdictPrinted { line });
            }
        }
    }
    Ok(())
}

/// A rendered line: its physical lines (`first..=last`), its kept text, whether a sequence or a dropped character touched it, and whether it is `forced` (an unended string or a bidi control).
#[derive(Default)]
struct Rendered {
    first: usize,
    last: usize,
    text: String,
    hidden: bool,
    forced: bool,
}

/// A line a sequence or a dropped character touched is read by containment; others by first token. A forced line is a verdict.
fn verdict(r: &Rendered) -> bool {
    let word = r.text.contains("GATE");
    let first = r.text.split_whitespace().next() == Some("GATE");
    r.forced || if r.hidden { word } else { first }
}

/// Render `stdout` as a terminal shows it, under one reading: `skip` names the hidden bytes
/// a sequence passes over (`None`: none is removed). A line feed in a sequence ends the line unless `glue`.
fn render(stdout: &str, skip: Option<fn(char) -> bool>, glue: bool) -> Vec<Rendered> {
    let chars: Vec<char> = stdout.chars().collect();
    let mut out = Vec::new();
    let mut cur = Rendered::default();
    let mut i = 0;
    while i < chars.len() {
        let found = skip.and_then(|s| sequence_end(&chars, i, s));
        cur.forced |= found.is_some_and(|e| e > chars.len());
        let end = found.map(|e| e.min(chars.len()));
        let (seq, start) = (end.is_some(), cur.last);
        for &c in &chars[i..end.unwrap_or(i + 1)] {
            match c {
                '\n' if seq && glue => cur.last += 1,
                '\n' => {
                    let last = cur.last + 1;
                    out.push(std::mem::take(&mut cur));
                    (cur.first, cur.last, cur.hidden) = (if seq { start } else { last }, last, seq);
                }
                _ if seq => cur.hidden = true,
                _ => absorb(&mut cur, c),
            }
        }
        i = end.unwrap_or(i + 1);
    }
    out.push(cur);
    out
}

/// The index just past the sequence opening at `i`, or `None`. ESC, 0x20..=0x2f intermediates, one 0x30..=0x7e final;
/// `[` or U+009B opens CSI, `P X ] ^ _` or U+0090, U+0098, U+009D..=U+009F a string, other C1 is removed alone.
fn sequence_end(chars: &[char], i: usize, skip: fn(char) -> bool) -> Option<usize> {
    Some(match chars[i] {
        '\u{1b}' => escape_end(chars, i + 1, skip),
        '\u{9b}' => csi_end(chars, i + 1, skip),
        '\u{90}' | '\u{98}' | '\u{9d}' | '\u{9e}' | '\u{9f}' => string_end(chars, i + 1, chars[i]),
        '\u{80}'..='\u{9f}' => i + 1,
        _ => return None,
    })
}

/// Where a sequence body at `k` stops: `skip` bytes and 0x20..=`top` pass; others stop it.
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
        Some(&(c @ ('P' | 'X' | ']' | '^' | '_'))) => string_end(chars, end + 1, c),
        Some(&c) if ('\x30'..='\x7e').contains(&c) => end + 1,
        _ => end,
    }
}

/// The index just past a CSI body starting at `k`: then one final byte 0x40..=0x7e.
fn csi_end(chars: &[char], k: usize, skip: fn(char) -> bool) -> usize {
    let end = body_end(chars, k, skip, '\x3f');
    end + matches!(chars.get(end), Some('\x40'..='\x7e')) as usize
}

/// The index just past a control string at `k`, opened by `open`: OSC (`]`, U+009D) ends at BEL or ST;
/// DCS, SOS, PM and APC only at ST (ESC `\` or U+009C). CAN, SUB, ESC and C1 introducers abort it and are re-read.
fn string_end(chars: &[char], mut k: usize, open: char) -> usize {
    while let Some(&c) = chars.get(k) {
        match c {
            '\u{9c}' => return k + 1,
            '\u{7}' if matches!(open, ']' | '\u{9d}') => return k + 1,
            '\u{1b}' if chars.get(k + 1) == Some(&'\\') => return k + 2,
            '\u{90}' | '\u{98}' | '\u{9b}' | '\u{9d}'..='\u{9f}' => return k,
            '\u{18}' | '\u{1a}' | '\u{1b}' => return k,
            _ => k += 1,
        }
    }
    k + 1
}

fn cancels(c: char) -> bool {
    matches!(c, '\u{18}' | '\u{1a}' | '\u{1b}')
}

/// Tab and U+0020..=U+007E are kept. Fail closed: `G€ATE` is read as `GATE` and refused.
fn kept(c: char) -> bool {
    c == '\t' || ('\x20'..='\x7e').contains(&c)
}

/// Append `c` to the text if kept; any other character hides the line, and a bidi control forces it.
fn absorb(cur: &mut Rendered, c: char) {
    if kept(c) {
        cur.text.push(c);
    } else {
        cur.hidden = true;
        cur.forced |= bidi(c);
    }
}

fn bidi(c: char) -> bool {
    matches!(
        c,
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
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
