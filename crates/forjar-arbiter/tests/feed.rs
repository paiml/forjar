//! Falsification tests for the board/feed-v1 rules (contracts/live-board-v1.yaml).

use forjar_arbiter::feed::{parse, state, Fact, Feed, FeedError, Reading, State, FEED_STALE_S};
use serde_json::json;

const CANARY: &str = "canary_marker_q7";

fn fact(measured_at: u64, max_age_s: u64) -> Fact {
    Fact {
        value: Reading::Measured(json!(1)),
        measured_at,
        source: "src".into(),
        max_age_s,
    }
}

fn feed(generated_at: u64) -> Feed {
    Feed {
        schema: "board/feed-v1".into(),
        generated_at,
        facts: Default::default(),
    }
}

const GOOD: &str = r#"{"schema":"board/feed-v1","generated_at":100,"facts":{
  "demo-a.load":{"value":{"measured":1},"measured_at":100,"source":"src","max_age_s":60},
  "demo-a.disk":{"value":"not_measured","measured_at":90,"source":"src","max_age_s":60}}}"#;

/// `GOOD` with the second fact replaced by `fact_json`.
fn with_fact(fact_json: &str) -> String {
    GOOD.replace(
        r#""demo-a.disk":{"value":"not_measured","measured_at":90,"source":"src","max_age_s":60}"#,
        &format!(r#""demo-a.disk":{fact_json}"#),
    )
}

#[test]
fn age_boundary_is_fresh_and_one_more_second_is_stale() {
    let f = feed(1000);
    assert_eq!(state(&f, &fact(990, 10), 1000), State::Fresh(10));
    assert_eq!(state(&f, &fact(989, 10), 1000), State::Stale(Some(11)));
}

#[test]
fn feed_older_than_45s_stales_every_measured_fact() {
    let now = 10_000;
    let at_limit = feed(now - FEED_STALE_S);
    assert_eq!(state(&at_limit, &fact(now, u64::MAX), now), State::Fresh(0));
    let old = feed(now - FEED_STALE_S - 1);
    assert_eq!(
        state(&old, &fact(now, u64::MAX), now),
        State::Stale(Some(0))
    );
}

#[test]
fn future_timestamps_are_stale_with_unknown_age() {
    assert_eq!(state(&feed(500), &fact(501, 100), 500), State::Stale(None));
    assert_eq!(state(&feed(501), &fact(500, 100), 500), State::Stale(None));
}

#[test]
fn good_document_parses_with_not_measured_fact() {
    let parsed = parse(GOOD).expect("good document");
    assert_eq!(parsed.facts.len(), 2);
    assert_eq!(parsed.facts["demo-a.disk"].value, Reading::NotMeasured);
    let mut nm = fact(1000, 10);
    nm.value = Reading::NotMeasured;
    assert_eq!(state(&feed(1000), &nm, 1000), State::NotMeasured);
}

#[test]
fn measured_null_is_refused_as_shape() {
    let bad =
        with_fact(r#"{"value":{"measured":null},"measured_at":90,"source":"src","max_age_s":60}"#);
    assert_eq!(parse(&bad), Err(FeedError::Shape));
}

#[test]
fn unknown_and_missing_fields_are_refused_and_never_echoed() {
    let unknown = GOOD.replace("\"generated_at\":100", "\"generated_at\":100,\"extra\":1");
    assert_eq!(parse(&unknown), Err(FeedError::Shape));
    let missing = with_fact(r#"{"value":"not_measured","measured_at":90,"source":"src"}"#);
    assert_eq!(parse(&missing), Err(FeedError::Shape));
    let wrong_schema = GOOD.replace("board/feed-v1", "board/feed-v2");
    assert_eq!(parse(&wrong_schema), Err(FeedError::Schema));
    assert_eq!(parse("{"), Err(FeedError::Shape));

    // Errors are enum values; the document's own text must never appear in them.
    let echoing = GOOD.replace(
        "\"generated_at\":100",
        &format!("\"generated_at\":100,\"{CANARY}\":1"),
    );
    let cases = [
        parse(&echoing),
        parse(&GOOD.replace("100", &format!("\"{CANARY}\""))),
        parse(&format!("{{\"{CANARY}\"")),
    ];
    for result in cases {
        let err = result.expect_err("refused");
        let text = format!("{err:?}");
        assert!(!text.contains(CANARY), "error echoed the document: {text}");
    }
}
