//! The merges of the last hour: the names taken, the query, and a count that is never too low.
//! Every name is invented.

use forjar_arbiter::github::{args, merged_count, repo};
use serde_json::{json, Value};

/// When the query is sent: 2023-11-14T22:13:20Z.
const SENT: u64 = 1_700_000_000;
const INSIDE: &str = "2023-11-14T21:13:20Z";
const BEFORE: &str = "2023-11-14T21:13:19Z";

#[test]
fn only_strict_names_are_taken() {
    let long = format!("demo-org/{}", "a".repeat(91));
    assert!(repo(&long).is_ok(), "100 characters");
    let too_long = format!("{long}a");
    let bad = [
        "demo-a",
        "/demo-a",
        "demo-org/",
        "demo-org/demo-a/x",
        "demo-org/demo a",
        "demo-org/d\u{e9}mo",
        "demo-org/demo@a",
        "demo-org/demo-a\n",
        &too_long,
    ];
    for spec in bad {
        assert!(repo(spec).is_err(), "{spec}");
    }
}

#[test]
fn names_are_variables_and_only_times_are_asked_for() {
    let args = args(&repo("demo-org/demo_b.x").expect("a good name"));
    assert_eq!(args[..2], ["api", "graphql"]);
    let (query, rest): (Vec<_>, Vec<_>) = args[2..].iter().partition(|a| a.starts_with("query="));
    let want = ["-f", "-f", "o=demo-org", "-f", "n=demo_b.x"];
    assert_eq!(rest, want);
    let query = query[0];
    assert!(!query.contains("demo"), "{query}");
    assert!(query.contains("repository(owner: $o, name: $n)"), "{query}");
    assert!(
        query.contains("first: 50) { nodes { mergedAt updatedAt } }"),
        "{query}"
    );
    for word in ["title", "author", "body", "headRef", "Branch"] {
        assert!(!query.contains(word), "{word}");
    }
}

fn node(merged: &str, updated: &str) -> Value {
    json!({"mergedAt": merged, "updatedAt": updated})
}

/// An answer with these nodes.
fn answer(nodes: Vec<Value>) -> Value {
    json!({"data": {"repository": {"pullRequests": {"nodes": nodes}}}})
}

fn counted(answer: &Value) -> Option<u64> {
    merged_count(&answer.to_string(), SENT)
}

#[test]
fn merges_of_the_last_hour_are_counted_to_the_second() {
    let nodes = vec![
        node(INSIDE, INSIDE),
        node(BEFORE, INSIDE),
        node(INSIDE, INSIDE),
    ];
    assert_eq!(counted(&answer(nodes)), Some(2));
    assert_eq!(counted(&answer(vec![])), Some(0));
}

#[test]
fn a_full_page_that_does_not_reach_back_is_not_a_count() {
    let full = |last: &str| {
        let mut nodes = vec![node(INSIDE, INSIDE); 49];
        nodes.push(node(BEFORE, last));
        answer(nodes)
    };
    assert_eq!(counted(&full(INSIDE)), None);
    assert_eq!(counted(&full(BEFORE)), Some(49));
    let short = answer(vec![node(INSIDE, INSIDE); 49]);
    assert_eq!(counted(&short), Some(49));
}

#[test]
fn an_unreadable_part_is_not_counted() {
    for bad in [json!({}), node("soon", INSIDE), json!({"mergedAt": INSIDE})] {
        assert_eq!(counted(&answer(vec![bad.clone()])), None, "{bad}");
    }
    // Any error fails the query, whatever data came with it.
    let mut errors = answer(vec![node(INSIDE, INSIDE)]);
    errors["errors"] = json!([{"type": "NOT_FOUND"}]);
    assert_eq!(counted(&errors), None);
    let texts = [
        "",
        "{ half",
        "[]",
        r#"{"data": null}"#,
        r#"{"data": {"repository": null}}"#,
    ];
    for text in texts {
        assert_eq!(merged_count(text, SENT), None, "{text}");
    }
}
