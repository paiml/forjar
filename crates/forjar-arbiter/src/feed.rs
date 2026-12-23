//! The `board/feed-v1` document: strict parsing and refusals for a read-only fleet board.
//!
//! Pure data and rules. No I/O and no clock.
//! Bound to `contracts/live-board-v1.yaml`.

use provable_contracts_macros::contract;
use serde::de::{self, value::MapAccessDeserializer, Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

/// The only schema a feed may carry.
pub const SCHEMA: &str = "board/feed-v1";
/// The bundled demo feed. Every fact name carries the `demo-` prefix.
pub const DEMO: &str = include_str!("../demo/feed.json");

/// One value: measured JSON, or not measured.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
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
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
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
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Feed {
    /// Must equal [`SCHEMA`].
    pub schema: String,
    /// When the feed was written (unix seconds).
    pub generated_at: u64,
    /// Facts by name; a name given twice is refused.
    #[serde(deserialize_with = "unique_facts")]
    pub facts: BTreeMap<String, Fact>,
}

/// Why a document was refused. Never carries the document's own text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedError {
    /// Not a JSON object, a field missing, unknown, repeated or mistyped, a fact name
    /// repeated, or a fact holding a measured null.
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
    let feed = serde_json::from_str::<Object<Feed>>(text)
        .map_err(|_| FeedError::Shape)?
        .0;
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

/// A feed older than this, measured from its own `generated_at`, stales every measured fact.
pub const FEED_STALE_S: u64 = 45;

/// What the board shows for one fact at a given clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Measured and within its limit; the value's age in seconds.
    Fresh(u64),
    /// Stale; the age in seconds, or `None` when a timestamp is after `now`.
    Stale(Option<u64>),
    /// The source was not measured.
    NotMeasured,
}

/// The state of one fact at `now` (unix seconds).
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

/// A JSON object and nothing else: an array in its place is refused.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Obj<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Obj<T> {
            type Value = Object<T>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Object<T>, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        d.deserialize_map(Obj(PhantomData))
    }
}

/// The facts object, refusing a name that appears twice in any order.
fn unique_facts<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Fact>, D::Error> {
    struct Facts;
    impl<'de> Visitor<'de> for Facts {
        type Value = BTreeMap<String, Fact>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a JSON object of facts")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((name, fact)) = map.next_entry::<String, Object<Fact>>()? {
                if out.insert(name, fact.0).is_some() {
                    return Err(de::Error::custom("fact name repeated"));
                }
            }
            Ok(out)
        }
    }
    d.deserialize_map(Facts)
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
const TOKEN_PREFIXES: [&str; 10] = [
    concat!("gh", "p_"),
    concat!("gh", "o_"),
    concat!("gh", "s_"),
    concat!("gh", "u_"),
    concat!("gh", "r_"),
    concat!("github", "_pat_"),
    concat!("xox", "b-"),
    concat!("xox", "p-"),
    concat!("AK", "IA"),
    concat!("sk", "-"),
];

/// The at sign and its look-alikes.
const AT_SIGNS: [char; 3] = ['@', '\u{ff20}', '\u{fe6b}'];
/// The dot and its look-alikes.
const DOTS: [char; 4] = ['.', '\u{3002}', '\u{ff0e}', '\u{ff61}'];
/// Besides whitespace, the characters that leave an at sign with no local part.
const NOT_LOCAL: &str = "<>()[],;:\"`'";

/// True when the text holds an email address or a token-shaped run.
pub(crate) fn secret_text(text: &str) -> bool {
    holds_address(text) || is_token(text)
}

/// True when any at sign has a local character before it and a dotted domain after it.
fn holds_address(text: &str) -> bool {
    text.match_indices(|c: char| AT_SIGNS.contains(&c))
        .any(|(at, sign)| ends_local(&text[..at]) && starts_domain(&text[at + sign.len()..]))
}

/// True when the last character of `before` can end a local part.
fn ends_local(before: &str) -> bool {
    before
        .chars()
        .next_back()
        .is_some_and(|c| !c.is_whitespace() && !NOT_LOCAL.contains(c))
}

/// ASCII letters and digits, `-`, `_`, `+`, a dot, or any other non-ASCII character
/// that is neither whitespace nor an at sign.
fn in_domain(c: char) -> bool {
    let other = !c.is_ascii() && !c.is_whitespace() && !AT_SIGNS.contains(&c);
    c.is_ascii_alphanumeric() || "-_+.".contains(c) || other
}

/// True when the domain run at the start of `after`, end dots trimmed, holds a dot and
/// does not start with one.
fn starts_domain(after: &str) -> bool {
    let end = after.find(|c| !in_domain(c)).unwrap_or(after.len());
    let domain = after[..end].trim_end_matches(DOTS);
    !domain.starts_with(DOTS) && domain.contains(DOTS)
}

/// A token prefix that does not follow an ASCII letter or digit, then 16 or more of
/// `[A-Za-z0-9_-]`.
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

#[cfg(test)]
mod tests;
