//! The arbiter daemon's `runners.json` and `prs.json` as board facts: a few counts and a time
//! per file. Nothing else reaches the feed, and what cannot be read is not measured, never 0.

use crate::assets::read_file;
use crate::feed::{reading_of, Fact, Feed, SCHEMA};
use provable_contracts_macros::contract;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

/// The largest state file that is read.
pub const MAX_STATE: u64 = 1 << 20;
/// The longest age and the source label of the facts of each file.
const RUNNERS: (u64, &str) = (1800, "arbiter-runners");
const PRS: (u64, &str) = (1200, "arbiter-prs");

/// The facts of one `runners.json` text at `now`, dated by the file's `as_of`. Without a
/// usable `as_of` nothing is measured, and the facts are dated `now`.
#[contract("live-board-v1", equation = "arbiter_runners")]
pub fn facts(text: &str, now: u64) -> BTreeMap<String, Fact> {
    let (entity, as_of) = envelope(text, "arbiter/runners-v1");
    let count = |key: &str| entity[key].as_u64();
    let counts = [
        ("runners.busy", count("runners_busy")),
        ("runners.online", count("runners_online")),
        ("runners.declared", count("runners_declared")),
        ("runners.queued", queued(&entity)),
    ];
    dated(counts, as_of, now, RUNNERS)
}

/// The facts of one `prs.json` text at `now`, dated as [`facts`] dates its own.
#[contract("live-board-v1", equation = "arbiter_prs")]
pub fn prs_facts(text: &str, now: u64) -> BTreeMap<String, Fact> {
    let (entity, as_of) = envelope(text, "arbiter/prs-v1");
    // With a repository unmeasured every count would be too low.
    let complete = entity["summary"]["repos_unmeasured"].as_u64() == Some(0);
    let prs = entity["prs"].as_array().filter(|_| complete);
    let green = prs.and_then(|p| count(p, green_unmerged));
    let counts = [
        ("prs.green_unmerged", green),
        ("prs.red", prs.and_then(|p| count(p, red))),
    ];
    dated(counts, as_of, now, PRS)
}

/// The entity of a state file and the file's time. The time is `None` unless both schemas are
/// the expected ones and `as_of` can be read, and then nothing of the file is measured.
fn envelope(text: &str, schema: &str) -> (Value, Option<u64>) {
    let mut file: Value = serde_json::from_str(text).unwrap_or_default();
    let entity = file.get_mut("entity").map(Value::take).unwrap_or_default();
    let known = file["schema"] == "arbiter/latest-v1" && entity["schema"] == schema;
    let as_of = file["as_of"].as_str().filter(|_| known).and_then(unix_time);
    (entity, as_of)
}

/// One fact per count, dated `as_of`; without it nothing is measured and the facts are dated
/// `now`.
fn dated<const N: usize>(
    counts: [(&str, Option<u64>); N],
    as_of: Option<u64>,
    now: u64,
    (max_age_s, source): (u64, &str),
) -> BTreeMap<String, Fact> {
    let fact = |(name, n): (&str, Option<u64>)| {
        let fact = Fact {
            value: reading_of(as_of.and(n).map(Value::from)),
            measured_at: as_of.unwrap_or(now),
            source: source.to_string(),
            max_age_s,
        };
        (name.to_string(), fact)
    };
    counts.into_iter().map(fact).collect()
}

/// The entries `counted` says yes to; `None` when it cannot tell for one of them.
pub(crate) fn count(list: &[Value], counted: impl Fn(&Value) -> Option<bool>) -> Option<u64> {
    list.iter()
        .try_fold(0, |n, pr| Some(n + u64::from(counted(pr)?)))
}

/// A word of `checks` other than "red" and "green" is neither.
fn red(pr: &Value) -> Option<bool> {
    Some(pr["checks"].as_str()? == "red")
}

fn green_unmerged(pr: &Value) -> Option<bool> {
    let green = pr["checks"].as_str()? == "green";
    let draft = pr["draft"].as_bool()?;
    let could = green && !draft;
    match pr["merge_state"].as_str()? {
        // "UNKNOWN" is not computed yet and "" is a field the producer did not find: either
        // may be clean, so a count without this entry could be too low.
        "UNKNOWN" | "" if could => None,
        state => Some(could && state == "CLEAN"),
    }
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
pub(crate) fn unix_time(text: &str) -> Option<u64> {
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

/// The text of one state file in `dir`; an error names the file and why it cannot be read.
fn read_text(dir: &Path, name: &str) -> io::Result<String> {
    let path = dir.join(name);
    String::from_utf8(read_file(&path, MAX_STATE)?)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, format!("{path:?}: not UTF-8")))
}

/// One line for each state file in `dir` that cannot be read now.
pub fn unreadable(dir: &Path) -> Vec<String> {
    let why = |name| read_text(dir, name).err().map(|e| e.to_string());
    ["runners.json", "prs.json"]
        .into_iter()
        .filter_map(why)
        .collect()
}

/// The feed served at `now` for the state folder `dir`, which is read on each call.
pub fn body(dir: &Path, now: u64) -> Option<String> {
    body_with(dir, now, BTreeMap::new())
}

/// [`body`] with the facts `more` of another source.
pub fn body_with(dir: &Path, now: u64, more: BTreeMap<String, Fact>) -> Option<String> {
    let text = |name: &str| read_text(dir, name).unwrap_or_default();
    let mut all = facts(&text("runners.json"), now);
    all.extend(prs_facts(&text("prs.json"), now));
    all.extend(more);
    let feed = Feed {
        schema: SCHEMA.to_string(),
        generated_at: now,
        facts: all,
    };
    serde_json::to_string(&feed).ok()
}
