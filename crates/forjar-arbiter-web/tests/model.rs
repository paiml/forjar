//! Rows for each state, the age boundaries, and "not measured is never 0".

use forjar_arbiter::feed::{demo_feed, Fact, Feed, Reading, FEED_STALE_S, SCHEMA};
use forjar_arbiter_web::model::{age_text, rows, Row, NOT_MEASURED, UNKNOWN_AGE};
use serde_json::{json, Value};

/// The one row of a feed with one fact.
fn one(value: Reading, generated_at: u64, measured_at: u64, now: u64) -> Row {
    let fact = Fact {
        value,
        measured_at,
        source: "demo-src".into(),
        max_age_s: 30,
    };
    let feed = Feed {
        schema: SCHEMA.into(),
        generated_at,
        facts: [("demo-a".to_string(), fact)].into(),
    };
    rows(&feed, now).remove(0)
}

fn measured(v: Value) -> Reading {
    Reading::Measured(v)
}

#[test]
fn fresh_at_the_limit_and_stale_one_second_later() {
    let at = one(measured(json!(7)), 100, 100, 130);
    assert_eq!((at.word, at.age.as_str(), at.grey), ("fresh", "30s", false));
    let past = one(measured(json!(7)), 100, 100, 131);
    assert_eq!(
        (past.word, past.age.as_str(), past.grey),
        ("stale", "31s", true)
    );
    assert_eq!(past.value, "7", "a stale row keeps its last value");
}

#[test]
fn an_old_feed_greys_a_value_inside_its_own_limit() {
    let now = 100 + FEED_STALE_S + 1;
    let row = one(measured(json!(7)), 100, now - 1, now);
    assert_eq!((row.word, row.grey), ("stale", true));
}

#[test]
fn a_time_after_now_says_the_age_is_unknown() {
    let row = one(measured(json!(7)), 100, 200, 110);
    assert_eq!((row.word, row.age.as_str()), ("stale", UNKNOWN_AGE));
    let unmeasured = one(Reading::NotMeasured, 100, 200, 110);
    assert_eq!(
        unmeasured.age, "-",
        "nothing was measured, so nothing has an age"
    );
}

#[test]
fn not_measured_shows_words_never_zero_or_nothing() {
    let row = one(Reading::NotMeasured, 100, 100, 105);
    assert_eq!(row.value, NOT_MEASURED);
    assert_eq!(
        (row.word, row.age.as_str(), row.grey),
        (NOT_MEASURED, "-", true)
    );
}

#[test]
fn measured_values_read_as_text() {
    let text = |v| one(measured(v), 100, 100, 100).value;
    assert_eq!(text(json!(0)), "0");
    assert_eq!(text(json!("ok")), "ok");
    assert_eq!(text(json!("  ")), "(empty)");
    assert_eq!(text(json!({"p50": 11})), r#"{"p50":11}"#);
}

#[test]
fn age_text_changes_unit_at_each_boundary() {
    for (secs, want) in [
        (0, "0s"),
        (59, "59s"),
        (60, "1m 0s"),
        (3599, "59m 59s"),
        (3600, "1h 0m"),
        (86_399, "23h 59m"),
        (86_400, "1d 0h"),
    ] {
        assert_eq!(age_text(secs), want, "{secs}");
    }
}

#[test]
fn the_demo_has_one_row_per_fact_in_name_order() {
    let feed = demo_feed().expect("demo feed");
    let names: Vec<String> = rows(&feed, 1000).into_iter().map(|r| r.name).collect();
    let want: Vec<String> = feed.facts.keys().cloned().collect();
    assert_eq!(names, want);
}
