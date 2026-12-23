//! The rows the board shows for one feed at one clock. No drawing, no I/O.

use forjar_arbiter::feed::{state, Fact, Feed, Reading, State};
use provable_contracts_macros::contract;
use serde_json::Value;

/// The words for a value that was not measured.
pub const NOT_MEASURED: &str = "not measured";
/// The words for an age that cannot be known.
pub const UNKNOWN_AGE: &str = "age unknown";

/// One fact as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The fact's name.
    pub name: String,
    /// The value, or "not measured".
    pub value: String,
    /// The state as a word, so colour is never the only sign.
    pub word: &'static str,
    /// How old the value is.
    pub age: String,
    /// True for every state but fresh.
    pub grey: bool,
}

/// One row per fact, in name order.
pub fn rows(feed: &Feed, now: u64) -> Vec<Row> {
    let facts = feed.facts.iter();
    facts
        .map(|(name, fact)| row(name, fact, state(feed, fact, now), now))
        .collect()
}

/// The words for one fact in the state `state` gave it.
#[contract("live-board-v1", equation = "page_row")]
fn row(name: &str, fact: &Fact, at: State, now: u64) -> Row {
    let (word, age) = match at {
        State::Fresh(a) => ("fresh", Some(a)),
        State::Stale(a) => ("stale", a),
        // No state age here: this is the time since the source was last tried.
        State::NotMeasured => (NOT_MEASURED, now.checked_sub(fact.measured_at)),
    };
    Row {
        name: name.to_string(),
        value: value_text(&fact.value),
        word,
        age: age.map_or_else(|| UNKNOWN_AGE.to_string(), age_text),
        grey: !matches!(at, State::Fresh(_)),
    }
}

/// A string as it is, other JSON in compact form. Never an empty cell.
fn value_text(value: &Reading) -> String {
    match value {
        Reading::NotMeasured => NOT_MEASURED.to_string(),
        Reading::Measured(Value::String(s)) if s.trim().is_empty() => "(empty)".to_string(),
        Reading::Measured(Value::String(s)) => s.clone(),
        Reading::Measured(v) => v.to_string(),
    }
}

/// Seconds in the two largest units that apply.
pub fn age_text(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m {}s", secs / 60, secs % 60),
        3600..=86_399 => format!("{}h {}m", secs / 3600, secs % 3600 / 60),
        _ => format!("{}d {}h", secs / 86_400, secs % 86_400 / 3600),
    }
}
