//! The `board/feed-v1` document: measured values with their age, for a read-only fleet board.
//!
//! Pure data and rules. No I/O and no clock: every caller passes `now`.
//! Bound to `contracts/live-board-v1.yaml`.

use provable_contracts_macros::contract;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// The only schema a feed may carry.
pub const SCHEMA: &str = "board/feed-v1";
/// A feed older than this many seconds makes every measured fact stale.
pub const FEED_STALE_S: u64 = 45;
/// The bundled demo feed. Every fact name carries the `demo-` prefix.
pub const DEMO: &str = include_str!("../demo/feed.json");

/// One value: measured JSON, or not measured.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reading {
    /// A value read from its source.
    Measured(Value),
    /// The source could not be read. Shown as "not measured", never as 0.
    NotMeasured,
}

/// Turns an optional source value into a reading. Absent and JSON null are not measured.
#[contract("live-board-v1", equation = "not_measured_never_zero")]
pub fn reading_of(value: Option<Value>) -> Reading {
    match value {
        None | Some(Value::Null) => Reading::NotMeasured,
        Some(v) => Reading::Measured(v),
    }
}

/// One named value with its own timestamp and freshness limit.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    /// The value, or not measured.
    pub value: Reading,
    /// When the source was read (unix seconds).
    pub measured_at: u64,
    /// Where the value came from.
    pub source: String,
    /// Seconds after `measured_at` before the value is stale.
    pub max_age_s: u64,
}

/// A whole board document.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feed {
    /// Must equal [`SCHEMA`].
    pub schema: String,
    /// When the feed was written (unix seconds).
    pub generated_at: u64,
    /// Facts by name.
    pub facts: BTreeMap<String, Fact>,
}

/// The state of one fact at a given `now`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Measured and within its limit; the value's age in seconds.
    Fresh(u64),
    /// Stale; the age in seconds, or `None` when a timestamp is after `now`.
    Stale(Option<u64>),
    /// The source was not measured.
    NotMeasured,
}

/// The age rule: fresh only if measured, within its limit and the feed is within 45 s.
#[contract("live-board-v1", equation = "age_rule")]
pub fn state(feed: &Feed, fact: &Fact, now: u64) -> State {
    let measured = matches!(fact.value, Reading::Measured(_));
    let feed_age = now.checked_sub(feed.generated_at);
    let age = feed_age.and(now.checked_sub(fact.measured_at));
    match (measured, age, feed_age) {
        (false, _, _) => State::NotMeasured,
        (true, Some(a), Some(f)) if f <= FEED_STALE_S && a <= fact.max_age_s => State::Fresh(a),
        (true, age, _) => State::Stale(age),
    }
}

/// Why a document was refused. Never carries the document's own text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedError {
    /// Not JSON, a field is missing, unknown or mistyped, or a fact holds a measured null.
    Shape,
    /// The schema is not `board/feed-v1`.
    Schema,
    /// A name, source or measured string is secret-shaped.
    Secret {
        /// Where it sits, as `facts[<key position>].<field>`. Never the text.
        path: String,
    },
}

/// Parses and checks one feed document; the error never echoes serde's message.
#[contract("live-board-v1", equation = "feed_shape")]
pub fn parse(text: &str) -> Result<Feed, FeedError> {
    let feed: Feed = serde_json::from_str(text).map_err(|_| FeedError::Shape)?;
    if feed.schema != SCHEMA {
        return Err(FeedError::Schema);
    }
    if feed
        .facts
        .values()
        .any(|f| matches!(f.value, Reading::Measured(Value::Null)))
    {
        return Err(FeedError::Shape);
    }
    no_secrets(&feed)?;
    Ok(feed)
}

/// The bundled demo feed, parsed.
pub fn demo_feed() -> Result<Feed, FeedError> {
    parse(DEMO)
}

/// Refuses a feed whose names, sources or measured strings are secret-shaped.
#[contract("live-board-v1", equation = "no_secrets")]
fn no_secrets(feed: &Feed) -> Result<(), FeedError> {
    match secret_path(feed) {
        Some(path) => Err(FeedError::Secret { path }),
        None => Ok(()),
    }
}

/// Where the first secret-shaped text sits: key position and field, never the text.
fn secret_path(feed: &Feed) -> Option<String> {
    feed.facts.iter().enumerate().find_map(|(i, (name, fact))| {
        let field = if secret_text(name) {
            "name"
        } else if secret_text(&fact.source) {
            "source"
        } else if matches!(&fact.value, Reading::Measured(v) if json_has_secret(v)) {
            "value"
        } else {
            return None;
        };
        Some(format!("facts[{i}].{field}"))
    })
}

/// True when a JSON string, or any key or string below it, is secret-shaped.
fn json_has_secret(v: &Value) -> bool {
    match v {
        Value::String(s) => secret_text(s),
        Value::Array(a) => a.iter().any(json_has_secret),
        Value::Object(m) => m.iter().any(|(k, v)| secret_text(k) || json_has_secret(v)),
        _ => false,
    }
}

/// Token prefixes, built from parts so the source holds no token-shaped literal.
const TOKEN_PREFIXES: [&str; 6] = [
    concat!("gh", "p_"),
    concat!("gh", "o_"),
    concat!("gh", "s_"),
    concat!("github", "_pat_"),
    concat!("xox", "b-"),
    concat!("sk", "-"),
];

/// True when the text holds an email address or a token-shaped run.
fn secret_text(text: &str) -> bool {
    let candidates = text.split(|c: char| !(c.is_ascii_alphanumeric() || "._+-@".contains(c)));
    candidates.into_iter().any(is_email) || is_token(text)
}

/// `local@domain.tld`: sentence dots trimmed, split at the last `@`, a non-empty local part,
/// and a dotted domain with no `@`.
fn is_email(w: &str) -> bool {
    w.trim_matches('.')
        .rsplit_once('@')
        .is_some_and(|(local, domain)| {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !domain.contains('@')
        })
}

/// A token prefix that does not follow a letter or digit, then 16 or more of `[A-Za-z0-9_-]`.
fn is_token(text: &str) -> bool {
    TOKEN_PREFIXES.iter().any(|p| {
        text.match_indices(p).any(|(at, _)| {
            let after_word = text[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric());
            let run = text[at + p.len()..]
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
                .count();
            !after_word && run >= 16
        })
    })
}
