//! The `board/feed-v1` document: measured values with their age, for a read-only fleet board.
//!
//! Pure data and rules. No I/O and no clock: every caller passes `now`.
//! Bound to `contracts/live-board-v1.yaml`.

use provable_contracts_macros::contract;
use serde::Deserialize;
use std::collections::BTreeMap;

/// The only schema a feed may carry.
pub const SCHEMA: &str = "board/feed-v1";
/// A feed older than this many seconds makes every measured fact stale.
pub const FEED_STALE_S: u64 = 45;

/// One value: measured JSON, or not measured.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reading {
    /// A value read from its source.
    Measured(serde_json::Value),
    /// The source could not be read. Shown as "not measured", never as 0.
    NotMeasured,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedError {
    /// Not JSON, a field is missing, unknown or mistyped, or a fact holds a measured null.
    Shape,
    /// The schema is not `board/feed-v1`.
    Schema,
}

/// Parses and checks one feed document; the error never echoes serde's message.
#[contract("live-board-v1", equation = "feed_shape")]
pub fn parse(text: &str) -> Result<Feed, FeedError> {
    let feed: Feed = serde_json::from_str(text).map_err(|_| FeedError::Shape)?;
    if feed.schema != SCHEMA {
        return Err(FeedError::Schema);
    }
    let null = |f: &Fact| matches!(f.value, Reading::Measured(serde_json::Value::Null));
    if feed.facts.values().any(null) {
        return Err(FeedError::Shape);
    }
    Ok(feed)
}
