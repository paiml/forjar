//! The words of a sentence about a main: how long, and which checks failed. Every name is
//! invented.

use forjar_arbiter::feed::{parse, Fact, Feed, Reading, SCHEMA};
use forjar_arbiter::github::{duration, failing};
use serde_json::json;

#[test]
fn a_duration_has_its_two_largest_units_of_minutes_hours_and_days() {
    let cases = [
        (0, "0m"),
        (59, "0m"),
        (60, "1m"),
        (3599, "59m"),
        (3600, "1h 0m"),
        (86_399, "23h 59m"),
        (86_400, "1d 0h"),
        (90_000, "1d 1h"),
    ];
    for (secs, said) in cases {
        assert_eq!(duration(secs), said, "{secs}");
    }
}

fn of(names: &[&str]) -> String {
    failing(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>())
}

#[test]
fn the_job_is_the_first_failed_one_and_the_rest_are_counted() {
    assert_eq!(of(&[]), "");
    assert_eq!(of(&["demo-a"]), ": demo-a");
    assert_eq!(of(&["demo-a", "demo-b", "demo-c"]), ": demo-a +2");
    let long = "d".repeat(200);
    assert_eq!(of(&[long.as_str()]), format!(": {}", "d".repeat(60)));
}

/// Whether a feed that holds what is said of this job parses.
fn feed_parses(job: &str) -> bool {
    let fact = Fact {
        value: Reading::Measured(json!(format!("red, 1m{}", of(&[job])))),
        measured_at: 1,
        source: "github".into(),
        max_age_s: 120,
    };
    let feed = Feed {
        schema: SCHEMA.into(),
        generated_at: 1,
        facts: [("main.demo-a.state".to_string(), fact)].into(),
    };
    parse(&serde_json::to_string(&feed).expect("to text")).is_ok()
}

#[test]
fn a_job_name_the_feed_would_refuse_is_withheld() {
    // The second is no address until its control character is replaced.
    for job in ["deploy for demo@example.com", "demo@example\u{1}.com"] {
        assert_eq!(of(&[job]), ": (name withheld)");
        assert!(feed_parses(job), "{job:?}");
    }
    assert_eq!(of(&["demo\tjob"]), ": demo\u{fffd}job");
}

#[test]
fn characters_that_are_not_seen_are_replaced() {
    // Text direction marks and overrides, zero-width characters, joiners, the line and
    // paragraph separators, fillers and tag characters.
    for hidden in [
        '\u{ad}',
        '\u{61c}',
        '\u{115f}',
        '\u{180e}',
        '\u{200b}',
        '\u{200f}',
        '\u{2028}',
        '\u{2029}',
        '\u{202e}',
        '\u{2066}',
        '\u{2069}',
        '\u{3164}',
        '\u{feff}',
        '\u{ffa0}',
        '\u{fffb}',
        '\u{e0001}',
        '\u{e007f}',
    ] {
        let name = format!("demo{hidden}job");
        assert_eq!(of(&[name.as_str()]), ": demo\u{fffd}job", "{hidden:?}");
    }
    assert_eq!(of(&["demo-ärger ✓ job"]), ": demo-ärger ✓ job");
}
