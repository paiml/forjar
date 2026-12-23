//! The arbiter daemon's `runners.json` as board facts: four numbers and one time. Nothing
//! else of the file reaches the feed, and what cannot be read is not measured, never 0.

use crate::assets::read_file;
use crate::feed::{reading_of, Fact, Feed, SCHEMA};
use provable_contracts_macros::contract;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// The largest state file that is read.
pub const MAX_STATE: u64 = 1 << 20;
const MAX_AGE_S: u64 = 1800;
const SOURCE: &str = "arbiter-runners";

/// The facts of one `runners.json` text at `now`, dated by the file's `as_of`. Without a
/// usable `as_of` nothing is measured, and the facts are dated `now`.
#[contract("live-board-v1", equation = "arbiter_runners")]
pub fn facts(text: &str, now: u64) -> BTreeMap<String, Fact> {
    let file: Value = serde_json::from_str(text).unwrap_or_default();
    let entity = &file["entity"];
    let known = file["schema"] == "arbiter/latest-v1" && entity["schema"] == "arbiter/runners-v1";
    let as_of = file["as_of"].as_str().filter(|_| known).and_then(unix_time);
    let count = |key: &str| entity[key].as_u64();
    [
        ("runners.busy", count("runners_busy")),
        ("runners.online", count("runners_online")),
        ("runners.declared", count("runners_declared")),
        ("runners.queued", queued(entity)),
    ]
    .into_iter()
    .map(|(name, n)| {
        let fact = Fact {
            value: reading_of(as_of.and(n).map(Value::from)),
            measured_at: as_of.unwrap_or(now),
            source: SOURCE.to_string(),
            max_age_s: MAX_AGE_S,
        };
        (name.to_string(), fact)
    })
    .collect()
}

/// The jobs of every pool and those of no pool; `None` unless each is an integer.
fn queued(entity: &Value) -> Option<u64> {
    let unassigned = entity["unassigned_queued_jobs"].as_u64()?;
    entity["pools"]
        .as_object()?
        .values()
        .try_fold(unassigned, |sum, pool| {
            sum.checked_add(pool["queued_jobs"].as_u64()?)
        })
}

/// `YYYY-MM-DDTHH:MM:SSZ` as unix seconds; `None` for any other text, a day or time the
/// calendar does not have, or a year before 1970.
fn unix_time(text: &str) -> Option<u64> {
    let shape = b"0000-00-00T00:00:00Z";
    let fits = |(c, s): (&u8, &u8)| {
        if *s == b'0' {
            c.is_ascii_digit()
        } else {
            c == s
        }
    };
    let b = text.as_bytes();
    if b.len() != shape.len() || !b.iter().zip(shape).all(fits) {
        return None;
    }
    let n = |at: std::ops::Range<usize>| b[at].iter().fold(0, |n, c| n * 10 + u64::from(c - b'0'));
    let (year, month, day) = (n(0..4), n(5..7), n(8..10));
    let (hour, minute, second) = (n(11..13), n(14..16), n(17..19));
    let leap = year % 4 == 0 && year % 100 != 0 || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + u64::from(leap),
        _ => 0,
    };
    if year < 1970 || !(1..=days).contains(&day) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // Days from the civil date, counted in years that begin in March.
    let year = year - u64::from(month <= 2);
    let of_era = year % 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let since_1970 = year / 400 * 146_097 + of_cycle - 719_468;
    Some(since_1970 * 86_400 + hour * 3600 + minute * 60 + second)
}

/// The feed served at `now` for the state folder `dir`, which is read on each call.
pub fn body(dir: &Path, now: u64) -> Option<String> {
    let text = read_file(&dir.join("runners.json"), MAX_STATE)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default();
    let feed = Feed {
        schema: SCHEMA.to_string(),
        generated_at: now,
        facts: facts(&text, now),
    };
    serde_json::to_string(&feed).ok()
}
