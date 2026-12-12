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

/// Refuse output that prints a verdict line, judged under each reading of [`render`].
/// Fail closed: a coloured line that only mentions `GATE` is refused on purpose.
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

/// A rendered line: its physical lines (`first..=last`), its text, whether a sequence or hidden byte touched it, and whether it opens a control string that never ends.
#[derive(Default)]
struct Rendered {
    first: usize,
    last: usize,
    text: String,
    hidden: bool,
    open: bool,
}

/// A line a sequence or hidden byte touched is read by containment; others by first token. An open string is a verdict.
fn verdict(r: &Rendered) -> bool {
    r.open
        || match r.hidden {
            true => visible(&r.text).contains("GATE"),
            false => r.text.split_whitespace().next() == Some("GATE"),
        }
}

/// Render `stdout` as a terminal shows it, under one reading: `skip` names the hidden
/// bytes a sequence passes over (`None`: none is removed). A line feed inside a
/// sequence ends the rendered line, unless `glue` drops it.
fn render(stdout: &str, skip: Option<fn(char) -> bool>, glue: bool) -> Vec<Rendered> {
    let chars: Vec<char> = stdout.chars().collect();
    let mut out = Vec::new();
    let mut cur = Rendered::default();
    let mut i = 0;
    while i < chars.len() {
        let found = skip.and_then(|s| sequence_end(&chars, i, s));
        cur.open |= found.is_some_and(|e| e > chars.len());
        let end = found.map(|e| e.min(chars.len()));
        let (seq, start) = (end.is_some(), cur.last);
        for &c in &chars[i..end.unwrap_or(i + 1)] {
            match c {
                '\n' if seq && glue => cur.last += 1,
                '\n' => {
                    let first = if seq { start } else { cur.last + 1 };
                    let next = Rendered {
                        first,
                        last: cur.last + 1,
                        hidden: seq,
                        ..Default::default()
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

/// The index just past the sequence opening at `i`, or `None`. ESC, 0x20..=0x2f
/// intermediates, one 0x30..=0x7e final; `[` opens a CSI body, `P X ] ^ _` a string.
/// U+009B opens CSI; U+0090, U+0098, U+009D..=U+009F open a string; other C1 is removed alone.
fn sequence_end(chars: &[char], i: usize, skip: fn(char) -> bool) -> Option<usize> {
    Some(match chars[i] {
        '\u{1b}' => escape_end(chars, i + 1, skip),
        '\u{9b}' => csi_end(chars, i + 1, skip),
        '\u{90}' | '\u{98}' | '\u{9d}' | '\u{9e}' | '\u{9f}' => string_end(chars, i + 1),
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

/// The index just past a control string at `k`: it runs to BEL or ST (ESC `\` or U+009C).
/// CAN, SUB and a bare ESC abort it; a line feed is part of it. Never ended: one past `len`.
fn string_end(chars: &[char], mut k: usize) -> usize {
    while let Some(&c) = chars.get(k) {
        match c {
            '\u{7}' | '\u{9c}' => return k + 1,
            '\u{1b}' if chars.get(k + 1) == Some(&'\\') => return k + 2,
            '\u{18}' | '\u{1a}' | '\u{1b}' => return k,
            _ => k += 1,
        }
    }
    k + 1
}

/// Whether `c` cancels an open sequence: CAN, SUB and ESC.
fn cancels(c: char) -> bool {
    matches!(c, '\u{18}' | '\u{1a}' | '\u{1b}')
}

/// Inclusive ranges checked by [`is_hidden`]: DEL, C1 (U+009B is the 8-bit CSI), the
/// invisible marks, zero-width and bidi format characters, separators, the BOM, variation selectors, tags.
const HIDDEN: [(char, char); 17] = [
    ('\u{7f}', '\u{7f}'),
    ('\u{80}', '\u{9f}'),
    ('\u{ad}', '\u{ad}'),
    ('\u{34f}', '\u{34f}'),
    ('\u{61c}', '\u{61c}'),
    ('\u{115f}', '\u{1160}'),
    ('\u{17b4}', '\u{17b5}'),
    ('\u{180b}', '\u{180d}'),
    ('\u{180e}', '\u{180e}'),
    ('\u{200b}', '\u{200f}'),
    ('\u{202a}', '\u{202e}'),
    ('\u{2028}', '\u{2029}'),
    ('\u{2060}', '\u{206f}'),
    ('\u{feff}', '\u{feff}'),
    ('\u{fe00}', '\u{fe0f}'),
    ('\u{e0001}', '\u{e0001}'),
    ('\u{e0020}', '\u{e007f}'),
];

/// A character a terminal may hide: a C0 control other than tab, or one in [`HIDDEN`].
///
/// Fail closed: each is deleted before the `GATE` test, so one placed inside the word
/// cannot keep a verdict from being read.
fn is_hidden(c: char) -> bool {
    (c < ' ' && c != '\t') || HIDDEN.iter().any(|&(lo, hi)| (lo..=hi).contains(&c))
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
