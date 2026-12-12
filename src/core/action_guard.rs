//! `action` resource kind, slice 2: the guard decision (#1946).
//!
//! An action may run only when every gate in its `depends_on` reads PASS. Fail
//! closed: a gate with no recorded verdict reads as UNMEASURED, and an action
//! with no gate among its dependencies never runs.

use std::collections::{HashMap, HashSet};
use std::str::Chars;

use super::gate_run::Outcome;

/// Why an action may not run, or may not stand once it has run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// `depends_on` names no gate at all.
    NoGate,
    /// The first guarding gate, in `depends_on` order, that did not read PASS.
    Blocked { gate: String, outcome: Outcome },
    /// The action's output holds a line that prints a `GATE ...` verdict, or a
    /// line this check cannot read as a terminal would. Only a gate may print a
    /// verdict. `line` is the first refused line, as the output holds it.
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

/// Refuse output with a verdict line; fail closed.
///
/// Each line is judged on its own, since no allowed sequence spans a line feed.
/// Only two escape shapes are read, see [`sequence`]. Any other escape, C1
/// character, bidi control or unterminated sequence refuses its line.
pub fn check_output(stdout: &str) -> Result<(), Refusal> {
    for line in stdout.split('\n') {
        let refused = match show(line) {
            None => true,
            Some(shown) => verdict(&shown),
        };
        if refused {
            return Err(Refusal::VerdictPrinted { line: line.into() });
        }
    }
    Ok(())
}

/// What a terminal shows of one line: the kept text, and whether a byte was hidden.
#[derive(Default)]
struct Shown {
    text: String,
    hidden: bool,
}

/// The text a terminal shows for `line`, or `None` when the line holds a shape
/// this check does not read.
fn show(line: &str) -> Option<Shown> {
    let mut shown = Shown::default();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => {
                sequence(&mut chars)?;
                shown.hidden = true;
            }
            c if forbidden(c) => return None,
            c if kept(c) => shown.text.push(c),
            _ => shown.hidden = true,
        }
    }
    Some(shown)
}

/// Consume the sequence that follows an ESC, or fail. Two shapes are allowed:
/// CSI is `[`, parameter bytes 0x30..=0x3f, intermediate bytes 0x20..=0x2f, then one
/// final byte 0x40..=0x7e. OSC is `]`, then text up to BEL or ESC `\`. Anything
/// else, including a sequence cut off by the end of the line, fails.
fn sequence(chars: &mut Chars<'_>) -> Option<()> {
    match chars.next()? {
        '[' => csi(chars),
        ']' => osc(chars),
        _ => None,
    }
}

/// A CSI body: parameter bytes, then intermediate bytes, then one final byte.
fn csi(chars: &mut Chars<'_>) -> Option<()> {
    let mut intermediates = false;
    loop {
        match chars.next()? {
            '\x30'..='\x3f' if !intermediates => {}
            '\x20'..='\x2f' => intermediates = true,
            '\x40'..='\x7e' => return Some(()),
            _ => return None,
        }
    }
}

/// An OSC body: text up to BEL, or up to ESC `\`. CAN, SUB and forbidden characters fail.
fn osc(chars: &mut Chars<'_>) -> Option<()> {
    loop {
        match chars.next()? {
            '\u{7}' => return Some(()),
            '\u{1b}' => return (chars.next()? == '\\').then_some(()),
            '\u{18}' | '\u{1a}' => return None,
            c if forbidden(c) => return None,
            _ => {}
        }
    }
}

/// A line a hidden byte touched is read by containment; a line with none by its first token.
fn verdict(shown: &Shown) -> bool {
    if shown.hidden {
        shown.text.contains("GATE")
    } else {
        shown.text.split_whitespace().next() == Some("GATE")
    }
}

/// Tab and U+0020..=U+007E are kept. Fail closed: `G€ATE` is read as `GATE` and refused.
fn kept(c: char) -> bool {
    c == '\t' || ('\x20'..='\x7e').contains(&c)
}

/// C1 controls and bidi controls: never valid in output, so their line is refused.
fn forbidden(c: char) -> bool {
    matches!(c, '\u{80}'..='\u{9f}')
        || matches!(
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
