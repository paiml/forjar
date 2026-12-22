//! The `board/feed-v1` document: strict parsing for a read-only fleet board.
//!
//! Pure data and rules. No I/O and no clock.
//! Bound to `contracts/live-board-v1.yaml`.

use provable_contracts_macros::contract;
use serde::de::{self, value::MapAccessDeserializer, Deserializer, MapAccess, Visitor};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;

/// The only schema a feed may carry.
pub const SCHEMA: &str = "board/feed-v1";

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
    /// Facts by name; a name given twice is refused.
    #[serde(deserialize_with = "unique_facts")]
    pub facts: BTreeMap<String, Fact>,
}

/// Why a document was refused. Never carries the document's own text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedError {
    /// Not a JSON object, a field missing, unknown, repeated or mistyped, a fact name
    /// repeated, or a fact holding a measured null.
    Shape,
    /// The schema is not `board/feed-v1`.
    Schema,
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
    let null = |f: &Fact| matches!(f.value, Reading::Measured(serde_json::Value::Null));
    if feed.facts.values().any(null) {
        return Err(FeedError::Shape);
    }
    Ok(feed)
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
