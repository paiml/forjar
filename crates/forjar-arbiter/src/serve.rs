//! Read-only board routing: the pure rules that decide what a request gets and what body it carries.
//!
//! Nothing here does I/O. The socket server that calls these functions is a later change.

use crate::feed::{parse, Feed};
use provable_contracts_macros::contract;

const DEMO_GENERATED_AT: i64 = 1000;

/// The answer a request gets from `route`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The feed.
    Ok,
    /// Host is missing, repeated, or is not this server's loopback name.
    Forbidden,
    /// Any method but GET.
    MethodNotAllowed,
    /// Any path but /feed.json.
    NotFound,
}

/// Host first, then method, then path. Only GET /feed.json on a loopback name is served.
#[contract("live-board-v1", equation = "read_only")]
pub fn route(method: &str, path: &str, host: Option<&str>, port: u16) -> Status {
    let names = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    if !host.is_some_and(|h| names.iter().any(|n| n == h)) {
        Status::Forbidden
    } else if method != "GET" {
        Status::MethodNotAllowed
    } else if path != "/feed.json" {
        Status::NotFound
    } else {
        Status::Ok
    }
}

/// Method, path and the Host value. Anything but exactly one Host header gives `None`,
/// which `route` refuses.
pub fn parse_head(head: &str) -> (&str, &str, Option<&str>) {
    let mut lines = head.split("\r\n");
    let mut parts = lines.next().unwrap_or("").split(' ');
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    let hosts: Vec<&str> = lines
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case("host").then(|| v.trim())
        })
        .collect();
    let host = match hosts.as_slice() {
        [one] => Some(*one),
        _ => None,
    };
    (method, path, host)
}

/// Moves every timestamp of `feed` by `now - 1000`, so the demo's fresh, stale and
/// not-measured mix holds at `now`. `None` when a shifted time leaves the u64 range.
pub fn shift(feed: &Feed, now: u64) -> Option<Feed> {
    let delta = i64::try_from(now).ok()?.checked_sub(DEMO_GENERATED_AT)?;
    let mv =
        |t: u64| -> Option<u64> { u64::try_from(i64::try_from(t).ok()?.checked_add(delta)?).ok() };
    let mut out = feed.clone();
    out.generated_at = mv(feed.generated_at)?;
    for fact in out.facts.values_mut() {
        fact.measured_at = mv(fact.measured_at)?;
    }
    Some(out)
}

/// The body served at `now` for `text`, a demo-dated document only: every timestamp is moved
/// by `now - 1000` so the demo keeps its fresh, stale and not-measured mix. On real data the
/// moved times would be wrong. The input goes through the feed rules first, so a document
/// they refuse is never served.
#[contract("live-board-v1", equation = "demo_body")]
pub fn demo_body(text: &str, now: u64) -> Option<String> {
    let feed = parse(text).ok()?;
    serde_json::to_string(&shift(&feed, now)?).ok()
}
