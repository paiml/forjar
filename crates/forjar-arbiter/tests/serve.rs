//! Tests for the read-only board routing (contracts/live-board-v1.yaml, read_only).

use forjar_arbiter::feed::{parse, state, Feed, State, DEMO};
use forjar_arbiter::serve::{demo_body, parse_head, route, shift, Status};
use std::time::{SystemTime, UNIX_EPOCH};

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs()
}

fn tag(s: &State) -> u8 {
    match s {
        State::Fresh(_) => 0,
        State::Stale(_) => 1,
        State::NotMeasured => 2,
    }
}

fn tags_at(now: u64) -> Vec<u8> {
    let text = demo_body(DEMO, now).expect("body");
    let feed: Feed = parse(&text).expect("parses");
    feed.facts
        .values()
        .map(|f| tag(&state(&feed, f, now)))
        .collect()
}

#[test]
fn route_is_read_only_and_host_bound() {
    let host = Some("127.0.0.1:8787");
    assert_eq!(route("GET", "/feed.json", host, 8787), Status::Ok);
    assert_eq!(
        route("GET", "/feed.json", Some("localhost:8787"), 8787),
        Status::Ok
    );
    assert_eq!(route("GET", "/feed.json", None, 8787), Status::Forbidden);
    assert_eq!(
        route("GET", "/feed.json", Some("evil.example:8787"), 8787),
        Status::Forbidden
    );
    assert_eq!(
        route("GET", "/feed.json", Some("127.0.0.1"), 8787),
        Status::Forbidden
    );
    assert_eq!(
        route("GET", "/feed.json", Some("localhost:9999"), 8787),
        Status::Forbidden
    );
    assert_eq!(
        route("POST", "/feed.json", host, 8787),
        Status::MethodNotAllowed
    );
    assert_eq!(
        route("HEAD", "/feed.json", host, 8787),
        Status::MethodNotAllowed
    );
    assert_eq!(route("GET", "/other", host, 8787), Status::NotFound);
}

#[test]
fn two_host_headers_are_refused() {
    let repeated = "GET /feed.json HTTP/1.1\r\nHost: 127.0.0.1:8787\r\nHost: evil.example\r\n\r\n";
    let (m, p, h) = parse_head(repeated);
    assert_eq!(route(m, p, h, 8787), Status::Forbidden);
    let spaced = "GET /feed.json HTTP/1.1\r\nHost: 127.0.0.1:8787\r\nHost : evil.example\r\n\r\n";
    let (m, p, h) = parse_head(spaced);
    assert_eq!(route(m, p, h, 8787), Status::Forbidden);
    let single = "GET /feed.json HTTP/1.1\r\nHost: 127.0.0.1:8787\r\n\r\n";
    let (m, p, h) = parse_head(single);
    assert_eq!(route(m, p, h, 8787), Status::Ok);
}

#[test]
fn unchecked_document_is_not_served() {
    let secret = r#"{"schema":"board/feed-v1","generated_at":1000,"facts":{"demo-a.load":{"value":{"measured":"ops@example.com"},"measured_at":1000,"source":"src","max_age_s":60}}}"#;
    assert_eq!(demo_body(secret, 1000), None);
    let foreign = DEMO.replace("board/feed-v1", "board/feed-v2");
    assert_eq!(demo_body(&foreign, 1000), None);
    assert!(demo_body(DEMO, 1000).is_some());
}

#[test]
fn mixed_states_kept_at_real_now() {
    let now = unix_now();
    let at_fixed = tags_at(1000);
    assert_eq!(tags_at(now), at_fixed);
    assert!(at_fixed.contains(&0) && at_fixed.contains(&1) && at_fixed.contains(&2));
}

#[test]
fn shift_is_identity_at_fixed_now_and_checked() {
    let feed = parse(DEMO).expect("demo");
    assert_eq!(shift(&feed, 1000), Some(feed.clone()));
    assert!(shift(&feed, 0).is_none());
    assert!(shift(&feed, u64::MAX).is_none());
}
