//! The merges of the last hour: the names taken, the query, and a count that is never too low.
//! Every name is invented.

use forjar_arbiter::github::{args, counts, repos, Repo};
use serde_json::{json, Value};

/// When the query is sent: 2023-11-14T22:13:20Z.
const SENT: u64 = 1_700_000_000;
const INSIDE: &str = "2023-11-14T21:13:20Z";
const BEFORE: &str = "2023-11-14T21:13:19Z";

fn take(specs: &[&str]) -> Result<Vec<Repo>, String> {
    repos(&specs.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

#[test]
fn only_strict_names_are_taken() {
    let long = format!("demo-org/{}", "a".repeat(91));
    assert_eq!(take(&[&long]).map(|r| r.len()), Ok(1), "100 characters");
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
        assert!(take(&[spec]).is_err(), "{spec}");
    }
}

#[test]
fn names_are_variables_and_only_times_are_asked_for() {
    let two = take(&["demo-org/demo-a", "demo-org/demo_b.x"]).expect("good names");
    let args = args(&two);
    assert_eq!(args[..2], ["api", "graphql"]);
    let (query, rest): (Vec<_>, Vec<_>) = args[2..].iter().partition(|a| a.starts_with("query="));
    let want = [
        "-f",
        "o0=demo-org",
        "-f",
        "n0=demo-a",
        "-f",
        "o1=demo-org",
        "-f",
        "n1=demo_b.x",
        "-f",
    ];
    assert_eq!(rest, want);
    let query = query[0];
    assert!(!query.contains("demo"), "{query}");
    assert!(
        query.contains("r1: repository(owner: $o1, name: $n1)"),
        "{query}"
    );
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

/// An answer for two repositories with these nodes.
fn answer(a: Vec<Value>, b: Vec<Value>) -> Value {
    let repo = |nodes| json!({"pullRequests": {"nodes": nodes}});
    json!({"data": {"r0": repo(a), "r1": repo(b)}})
}

fn counted(answer: &Value) -> Vec<Option<u64>> {
    counts(&answer.to_string(), 2, SENT)
}

#[test]
fn merges_of_the_last_hour_are_counted_to_the_second() {
    let a = vec![
        node(INSIDE, INSIDE),
        node(BEFORE, INSIDE),
        node(INSIDE, INSIDE),
    ];
    assert_eq!(counted(&answer(a, vec![])), [Some(2), Some(0)]);
}

#[test]
fn a_full_page_that_does_not_reach_back_is_not_a_count() {
    let full = |last: &str| {
        let mut nodes = vec![node(INSIDE, INSIDE); 49];
        nodes.push(node(BEFORE, last));
        nodes
    };
    let got = counted(&answer(full(INSIDE), full(BEFORE)));
    assert_eq!(got, [None, Some(49)]);
    let short = vec![node(INSIDE, INSIDE); 49];
    assert_eq!(counted(&answer(short, vec![])), [Some(49), Some(0)]);
}

#[test]
fn an_unreadable_part_is_not_counted() {
    let good = || vec![node(INSIDE, INSIDE)];
    for bad in [json!({}), node("soon", INSIDE), json!({"mergedAt": INSIDE})] {
        let got = counted(&answer(vec![bad.clone()], good()));
        assert_eq!(got, [None, Some(1)], "{bad}");
    }
    // A repository the service does not give, or any error, fails the whole query.
    let mut null = answer(good(), good());
    null["data"]["r0"] = Value::Null;
    assert_eq!(counted(&null), [None, None]);
    let mut errors = answer(good(), good());
    errors["errors"] = json!([{"type": "NOT_FOUND", "path": ["r1"]}]);
    assert_eq!(counted(&errors), [None, None]);
    for text in ["", "{ half", "[]", r#"{"data": null}"#, r#"{"data": []}"#] {
        assert_eq!(counts(text, 2, SENT), [None, None], "{text}");
    }
}
