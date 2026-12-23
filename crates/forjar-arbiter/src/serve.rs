//! Read-only board routing: what a request gets and what body it carries. No I/O here.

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
    /// Any path but the four that are served.
    NotFound,
    /// The page, at /.
    Page,
    /// The page's script.
    Script,
    /// The page's wasm.
    Wasm,
}

/// Host first, then method, then path. Only GET of four exact paths on a loopback name is served.
#[contract("live-board-v1", equation = "read_only")]
pub fn route(method: &str, path: &str, host: Option<&str>, port: u16) -> Status {
    let names = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    if !host.is_some_and(|h| names.iter().any(|n| n == h)) {
        Status::Forbidden
    } else if method != "GET" {
        Status::MethodNotAllowed
    } else {
        match path {
            "/feed.json" => Status::Ok,
            "/" => Status::Page,
            "/board.js" => Status::Script,
            "/board_bg.wasm" => Status::Wasm,
            _ => Status::NotFound,
        }
    }
}

/// Method, path and the Host value. A head that breaks a request-head rule of `read_only`,
/// or has not exactly one Host header, gives no Host, which `route` refuses.
pub fn parse_head(head: &str) -> (&str, &str, Option<&str>) {
    let mut lines = head.split("\r\n").take_while(|l| !l.is_empty());
    let bare = lines.clone().any(|l| l.contains(['\r', '\n']));
    let parts: Vec<&str> = lines.next().unwrap_or("").split(' ').collect();
    match parts[..] {
        [m, p, "HTTP/1.0" | "HTTP/1.1"] if !bare && !m.is_empty() && !p.is_empty() => {
            (m, p, one_host(lines))
        }
        _ => ("", "", None),
    }
}

/// The only Host value. `None` for none, two, or any malformed header line.
fn one_host<'a>(lines: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut host = None;
    for line in lines {
        let (name, value) = line.split_once(':').filter(|(n, _)| is_field_name(n))?;
        if name.eq_ignore_ascii_case("host") && host.replace(value).is_some() {
            return None;
        }
    }
    host.map(|v| v.trim_matches([' ', '\t']))
}

/// Not empty, and RFC 9110 token characters only.
fn is_field_name(name: &str) -> bool {
    let tchar = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    !name.is_empty() && name.bytes().all(tchar)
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

/// The body served at `now` for `text`, a demo-dated document only: its times are moved by
/// `now - 1000`, which would be wrong on real data. What the feed rules refuse is never served.
#[contract("live-board-v1", equation = "demo_body")]
pub fn demo_body(text: &str, now: u64) -> Option<String> {
    let feed = parse(text).ok()?;
    serde_json::to_string(&shift(&feed, now)?).ok()
}
