//! Falsification tests for the board/feed-v1 rules (contracts/live-board-v1.yaml).

use forjar_arbiter::feed::{
    demo_feed, parse, reading_of, state, Fact, Feed, FeedError, Reading, State, FEED_STALE_S,
};
use serde_json::json;

const CANARY: &str = "canary_marker_q7";
/// A token-shaped word, built from parts so this file holds no token literal.
const TOKEN: &str = concat!("gh", "p_", "abcdefghijklmnop");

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

/// A one-fact document with the given name, measured JSON and source.
fn doc(name: &str, value: &str, source: &str) -> String {
    format!(
        r#"{{"schema":"board/feed-v1","generated_at":100,"facts":{{"{name}":{{"value":{value},"measured_at":90,"source":"{source}","max_age_s":60}}}}}}"#
    )
}

#[test]
fn good_document_parses_with_not_measured_fact() {
    let parsed = parse(GOOD).expect("good document");
    assert_eq!(parsed.facts.len(), 2);
    assert_eq!(parsed.facts["demo-a.disk"].value, Reading::NotMeasured);
}

#[test]
fn absent_and_null_readings_are_not_measured() {
    assert_eq!(reading_of(None), Reading::NotMeasured);
    assert_eq!(reading_of(Some(json!(null))), Reading::NotMeasured);
    assert_eq!(reading_of(Some(json!(0))), Reading::Measured(json!(0)));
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

const NULL_FACT: &str =
    r#"{"value":{"measured":null},"measured_at":90,"source":"src","max_age_s":60}"#;
const NOT_FACT: &str = r#"{"value":"not_measured","measured_at":90,"source":"src","max_age_s":60}"#;
const OK_FACT: &str = r#"{"value":{"measured":1},"measured_at":90,"source":"src","max_age_s":60}"#;

#[test]
fn duplicate_fact_name_is_refused_whatever_the_order() {
    for (first, second) in [
        (NULL_FACT, OK_FACT),
        (OK_FACT, NULL_FACT),
        (NOT_FACT, OK_FACT),
        (OK_FACT, NOT_FACT),
    ] {
        let dup = format!(
            r#"{{"schema":"board/feed-v1","generated_at":100,"facts":{{"demo-a.disk":{first},"demo-a.disk":{second}}}}}"#
        );
        assert_eq!(parse(&dup), Err(FeedError::Shape), "{first} then {second}");
    }
}

#[test]
fn array_in_place_of_object_is_refused_at_feed_and_fact_level() {
    assert_eq!(parse(r#"["board/feed-v1",100,{}]"#), Err(FeedError::Shape));
    assert_eq!(parse("[]"), Err(FeedError::Shape));
    let as_fact = with_fact(r#"["not_measured",90,"src",60]"#);
    assert_eq!(parse(&as_fact), Err(FeedError::Shape));
}

#[test]
fn unknown_or_repeated_field_inside_a_fact_is_refused() {
    let unknown = with_fact(
        r#"{"value":"not_measured","measured_at":90,"source":"src","max_age_s":60,"extra":1}"#,
    );
    assert_eq!(parse(&unknown), Err(FeedError::Shape));
    let repeated = with_fact(
        r#"{"value":"not_measured","value":"not_measured","measured_at":90,"source":"src","max_age_s":60}"#,
    );
    assert_eq!(parse(&repeated), Err(FeedError::Shape));
}

/// Addresses that a mark, another script, a stray sign or a look-alike sign once hid.
const DISGUISED: [&str; 11] = [
    "jose\u{301}@example.com",
    "ops@mu\u{308}ller.de",
    "\u{bae}\u{bc1}\u{bb0}\u{bc1}\u{b95}\u{ba9}\u{bcd}@example.com",
    "a@\u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940}.\u{92d}\u{93e}\u{930}\u{924}",
    "ops@example.com@",
    "ops!@example.com",
    "ops\u{200b}@example.com",
    "ops\u{ff20}example.com",
    "ops\u{fe6b}example.com",
    "ops@example\u{3002}com",
    "ops@example\u{ff0e}com",
];

#[test]
fn secret_shapes_are_refused_by_path_only() {
    let email = "ops@example.com";
    let cases = [
        (doc(email, r#"{"measured":1}"#, "src"), "facts[0].name"),
        (
            doc("demo-a.load", r#"{"measured":"x@example.com"}"#, "src"),
            "facts[0].value",
        ),
        (
            doc(
                "demo-a.load",
                r#"{"measured":{"who@example.com":1}}"#,
                "src",
            ),
            "facts[0].value",
        ),
        (
            doc(
                "demo-a.load",
                &format!(r#"{{"measured":"{TOKEN}"}}"#),
                "src",
            ),
            "facts[0].value",
        ),
        (
            doc("demo-a.load", r#"{"measured":1}"#, email),
            "facts[0].source",
        ),
        (
            doc("jose\u{301}@example.com", r#"{"measured":1}"#, "src"),
            "facts[0].name",
        ),
        (
            doc("demo-a.load", r#"{"measured":1}"#, "ops\u{ff20}example.com"),
            "facts[0].source",
        ),
    ];
    let disguised = DISGUISED
        .iter()
        .chain(&["ops@example\u{ff61}com"])
        .map(|a| {
            let value = json!({ "measured": a }).to_string();
            (doc("demo-a.load", &value, "src"), "facts[0].value")
        });
    let mut accepted = Vec::new();
    for (text, path) in cases.into_iter().chain(disguised) {
        let Err(err) = parse(&text) else {
            accepted.push(text);
            continue;
        };
        assert_eq!(err, FeedError::Secret { path: path.into() });
        let shown = format!("{err:?}");
        assert!(
            !shown.contains("example.com") && !shown.contains(TOKEN),
            "{shown}"
        );
    }
    assert!(accepted.is_empty(), "secrets accepted: {accepted:#?}");
}

#[test]
fn shapes_that_only_look_like_secrets_pass() {
    let text = doc(
        "demo-a.load",
        r#"{"measured":"task-list risk-free"}"#,
        "src",
    );
    assert!(parse(&text).is_ok(), "ordinary words refused");
}

/// Rule: a demo fact name is `demo-` followed by lower-case ASCII letters and dots only.
#[test]
fn demo_feed_names_are_on_the_demo_allowlist() {
    let demo = demo_feed().expect("demo parses");
    assert_eq!(demo.facts.len(), 6);
    for name in demo.facts.keys() {
        let rest = name
            .strip_prefix("demo-")
            .unwrap_or_else(|| panic!("not a demo name: {name}"));
        assert!(
            rest.chars().all(|c| c.is_ascii_lowercase() || c == '.'),
            "off the allowlist: {name}"
        );
    }
}

/// Each token shape, in a value, after `=`, and quoted. Built from parts; no literal.
fn token_cases() -> Vec<String> {
    [
        concat!("gh", "p_", "abcdefghijklmnop"),
        concat!("gh", "o_", "abcdefghijklmnop"),
        concat!("gh", "s_", "abcdefghijklmnop"),
        concat!("github", "_pat_", "abcdefghijklmnop"),
        concat!("xox", "b-", "abcdefghijklmnop"),
        concat!("sk", "-ant-api03-", "abcdefghijklmnop"),
        concat!("gh", "u_", "abcdefghijklmnop"),
        concat!("gh", "r_", "abcdefghijklmnop"),
        concat!("xox", "p-", "abcdefghijklmnop"),
        concat!("AK", "IA", "ABCDEFGHIJKLMNOP"),
    ]
    .iter()
    .flat_map(|t| [format!("token={t}"), format!("\"{t}\"")])
    .collect()
}

#[test]
fn token_shapes_in_context_are_refused() {
    for text in token_cases() {
        let body = doc(
            "demo-a.load",
            &json!({ "measured": text }).to_string(),
            "src",
        );
        let err = parse(&body).expect_err("token refused");
        assert_eq!(
            err,
            FeedError::Secret {
                path: "facts[0].value".into()
            },
            "{text}"
        );
        assert!(!format!("{err:?}").contains("abcdefghijklmnop"));
    }
}

#[test]
fn address_shapes_in_context_are_refused() {
    for text in [
        "<ops@example.com>,",
        "mailto:ops@example.com",
        "Mail ops@example.com.",
        "a@b@example.com",
        "ops@example.com...",
        "x@@example.com",
        "ops@example+tag.com",
        "ops@+.com",
    ] {
        let body = doc(
            "demo-a.load",
            &json!({ "measured": text }).to_string(),
            "src",
        );
        let err = parse(&body).expect_err("address refused");
        assert_eq!(
            err,
            FeedError::Secret {
                path: "facts[0].value".into()
            },
            "{text}"
        );
    }
}

#[test]
fn non_ascii_local_parts_are_refused() {
    for text in ["ü@example.com", "naïve.é@example.com", "jürgen@example.com"] {
        let body = doc(
            "demo-a.load",
            &json!({ "measured": text }).to_string(),
            "src",
        );
        let err = parse(&body).expect_err("non-ASCII address refused");
        assert_eq!(
            err,
            FeedError::Secret {
                path: "facts[0].value".into()
            },
            "{text}"
        );
    }
}

#[test]
fn near_misses_pass() {
    // A prefix after a letter, a token run under 16, no local character before the at sign,
    // and a domain with no dot or a leading one.
    for text in [
        "task-listing-about-things",
        "ghp_short",
        "@example.com",
        "ops@localhost",
        "ops@localhost.",
        "AKIArbitrary",
        "é @example.com",
        "<@example.com>",
        "(@example.com)",
        "ops@.example.com",
    ] {
        let body = doc(
            "demo-a.load",
            &json!({ "measured": text }).to_string(),
            "src",
        );
        assert!(parse(&body).is_ok(), "near miss refused: {text}");
    }
}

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
fn not_measured_fact_is_never_fresh() {
    let mut nm = fact(1000, 10);
    nm.value = Reading::NotMeasured;
    assert_eq!(state(&feed(1000), &nm, 1000), State::NotMeasured);
}

/// The token rule needs 16 characters after the prefix: 15 pass, 16 are refused.
#[test]
fn token_run_bound_is_sixteen() {
    let with_run = |n: usize| {
        let word = format!("{}{}", concat!("gh", "p_"), "a".repeat(n));
        let value = json!({ "measured": word }).to_string();
        parse(&doc("demo-a.load", &value, "src"))
    };
    assert!(with_run(15).is_ok(), "a 15-character run refused");
    let path = "facts[0].value".into();
    assert_eq!(with_run(16), Err(FeedError::Secret { path }));
}

#[test]
fn a_secret_inside_a_measured_array_is_refused() {
    let list = format!(r#"{{"measured":[1,["{TOKEN}"]]}}"#);
    let refused = parse(&doc("demo-a.load", &list, "src")).expect_err("a token in a list");
    let path = "facts[0].value".into();
    assert_eq!(refused, FeedError::Secret { path });
    let plain = doc("demo-a.load", r#"{"measured":[1,"demo"]}"#, "src");
    assert!(parse(&plain).is_ok());
}
