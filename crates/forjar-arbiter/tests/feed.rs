//! Falsification tests for the board/feed-v1 document rules (contracts/live-board-v1.yaml).

use forjar_arbiter::feed::{parse, FeedError, Reading};

const CANARY: &str = "canary_marker_q7";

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
fn good_document_parses_with_not_measured_fact() {
    let parsed = parse(GOOD).expect("good document");
    assert_eq!(parsed.facts.len(), 2);
    assert_eq!(parsed.facts["demo-a.disk"].value, Reading::NotMeasured);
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
