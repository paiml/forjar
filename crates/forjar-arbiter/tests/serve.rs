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
    // Host is judged before the method.
    for bad in [None, Some("evil.example:8787")] {
        assert_eq!(route("POST", "/feed.json", bad, 8787), Status::Forbidden);
    }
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

const LINE: &str = "GET /feed.json HTTP/1.1\r\n";
const HOST: &str = "Host: 127.0.0.1:8787\r\n";

fn status(head: &str) -> Status {
    let (m, p, h) = parse_head(head);
    route(m, p, h, 8787)
}

#[test]
fn malformed_heads_are_refused() {
    let mut heads = vec![
        format!("{LINE}X-A: b\r\n Host: 127.0.0.1:8787\r\n\r\n"),
        format!("{LINE}X-A: b\r\n\tHost: 127.0.0.1:8787\r\n\r\n"),
        format!("{LINE}X: y\r\n\r\nHost: 127.0.0.1:8787"),
        format!("{LINE}X: a\nHost: evil.example\r\n{HOST}\r\n"),
        format!("{LINE}X: a\rHost: evil.example\r\n{HOST}\r\n"),
        format!("GET /feed.json\nX HTTP/1.1\r\n{HOST}\r\n"),
    ];
    let lines = [
        "GET /feed.json",
        "GET /feed.json junk x",
        "GET /feed.json HTTP/2.0",
        "GET /feed.json HTTP/1.1 x",
        "GET  /feed.json HTTP/1.1",
        " /feed.json HTTP/1.1",
        "GET  HTTP/1.1",
    ];
    heads.extend(lines.map(|l| format!("{l}\r\n{HOST}\r\n")));
    let headers = ["junk", ": empty", "X(y): 1", "X-\u{e9}: 1"];
    heads.extend(headers.map(|h| format!("{LINE}{HOST}{h}\r\n\r\n")));
    // A second Host header, spelt either way.
    for second in ["Host: evil.example", "Host : evil.example"] {
        heads.push(format!("{LINE}{HOST}{second}\r\n\r\n"));
    }
    // Only space and tab are trimmed from the Host value.
    heads.push(format!("{LINE}Host: 127.0.0.1:8787\u{a0}\r\n\r\n"));
    let served: Vec<&String> = heads
        .iter()
        .filter(|h| status(h) != Status::Forbidden)
        .collect();
    assert!(served.is_empty(), "heads not refused: {served:#?}");
}

#[test]
fn well_formed_heads_are_served() {
    for head in [
        format!("{LINE}{HOST}\r\n"),
        format!("GET /feed.json HTTP/1.0\r\n{HOST}\r\n"),
        format!("{LINE}host:127.0.0.1:8787\r\n\r\n"),
        format!("{LINE}Host: \t 127.0.0.1:8787 \t\r\n\r\n"),
        format!("{LINE}User-Agent: a b\r\n{HOST}X_!#$%&'*+.^`|~9: \r\n\r\n"),
        format!("{LINE}Host: 127.0.0.1:8787"),
    ] {
        assert_eq!(status(&head), Status::Ok, "{head:?}");
    }
}
