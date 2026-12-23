//! The merges of the last hour: the names taken, the query, and a count that is never too low.
//! Every name is invented.

use forjar_arbiter::feed::{parse, Feed, Reading, SCHEMA};
use forjar_arbiter::github::{args, counts, repo, repos, Held, Repo};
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
    let args = args(&two());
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
        query.contains(
            "states: MERGED, orderBy: {field: UPDATED_AT, direction: DESC}, first: 50) \
             { nodes { mergedAt updatedAt } }"
        ),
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
    json!({"data": {"r0": {"pullRequests": {"nodes": nodes}}}})
}

fn counted(answer: &Value) -> Option<u64> {
    counts(&answer.to_string(), 1, SENT)[0]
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
    let texts = [
        "",
        "{ half",
        "[]",
        r#"{"data": null}"#,
        r#"{"data": {"r0": null}}"#,
    ];
    for text in texts {
        assert_eq!(counts(text, 1, SENT), [None], "{text}");
    }
}

fn two() -> Vec<Repo> {
    repos(&["demo-org/demo-a".into(), "demo-org/demo_b.x".into()]).expect("good names")
}

#[test]
fn at_most_16_repositories_and_each_name_once() {
    let take = |specs: &[&str]| repos(&specs.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    // Facts are named by the name alone, and GitHub does not tell its cases apart.
    for twice in ["demo-org/demo-a", "demo-two/demo-a", "demo-org/DEMO-A"] {
        assert!(take(&["demo-org/demo-a", twice]).is_err(), "{twice}");
    }
    let many: Vec<String> = (0..17).map(|i| format!("demo-org/demo-{i}")).collect();
    assert_eq!(repos(&many[..16]).map(|r| r.len()), Ok(16));
    assert!(repos(&many).is_err());
}

#[test]
fn an_error_spoils_its_own_repo_or_without_one_of_ours_all() {
    let with = |errors: Value| {
        let repo = json!({"pullRequests": {"nodes": [node(INSIDE, INSIDE)]}});
        let mut answer = json!({"data": {"r0": repo, "r1": repo}});
        answer["errors"] = errors;
        counts(&answer.to_string(), 2, SENT)
    };
    // One unknown repository beside a good one, as the service answers it.
    let unknown = json!({"data": {"r0": {"pullRequests": {"nodes": []}}, "r1": null},
        "errors": [{"type": "NOT_FOUND", "path": ["r1"]}]});
    assert_eq!(counts(&unknown.to_string(), 2, SENT), [Some(0), None]);
    // An error inside a repository that still came back.
    let inside = json!([{"path": ["r0", "pullRequests", "nodes", 0]}]);
    assert_eq!(with(inside), [None, Some(1)]);
    assert_eq!(with(json!([])), [Some(1), Some(1)]);
    let bad = [
        json!([{"type": "planted"}]),
        json!([{"path": []}]),
        json!([{"path": ["r2"]}]),
        json!([{"path": ["rateLimit"]}]),
        json!([{"path": [0]}]),
        json!([{"path": ["r0"]}, {"type": "planted"}]),
        json!("planted"),
    ];
    for errors in bad {
        assert_eq!(with(errors.clone()), [None, None], "{errors}");
    }
}

/// The value and time of each fact, by name.
fn told(held: &Held, now: u64) -> Vec<(String, Option<u64>, u64)> {
    let facts = held.facts(&two(), now).into_iter();
    facts
        .map(|(name, f)| {
            assert_eq!((f.source.as_str(), f.max_age_s), ("github", 120));
            let value = match f.value {
                Reading::Measured(v) => v.as_u64(),
                Reading::NotMeasured => None,
            };
            (name, value, f.measured_at)
        })
        .collect()
}

#[test]
fn a_failed_query_keeps_the_old_count_with_its_old_time() {
    let [a, b, all] = ["demo-a.", "demo_b.x.", ""].map(|r| format!("flow.{r}merged_60m"));
    let mut held = Held::new(2);
    held.renew(&[Some(2), None], SENT);
    let want = vec![
        (a.clone(), Some(2), SENT),
        (b.clone(), None, SENT + 5),
        (all.clone(), None, SENT + 5),
    ];
    assert_eq!(told(&held, SENT + 5), want);
    // Each repository has been read once, never both at once: there is no sum yet.
    held.renew(&[None, Some(3)], SENT + 30);
    let want = vec![
        (a.clone(), Some(2), SENT),
        (b.clone(), Some(3), SENT + 30),
        (all.clone(), None, SENT + 31),
    ];
    assert_eq!(told(&held, SENT + 31), want);
    held.renew(&[Some(4), Some(1)], SENT + 60);
    held.renew(&[Some(9), None], SENT + 90);
    let want = vec![
        (a, Some(9), SENT + 90),
        (b, Some(1), SENT + 60),
        (all, Some(5), SENT + 60),
    ];
    assert_eq!(told(&held, SENT + 91), want);
}

#[test]
fn a_name_the_feed_would_refuse_as_a_key_is_not_taken() {
    for name in [
        "sk-learn-contrib-wrappers",
        "demo.sk-learn-contrib-wrappers",
    ] {
        let spec = format!("demo-org/{name}");
        let said = repo(&spec).expect_err(&spec);
        assert!(said.contains("looks like a key"), "{said}");
        assert!(!said.contains(name), "{said}");
        assert!(repos(&[spec]).is_err(), "{name}");
    }
}

#[test]
fn the_feed_of_a_taken_name_parses() {
    // Holds the same letters, inside a word.
    let taken = repos(&["demo-org/task-runner-for-everything-here".into()]).expect("taken");
    let feed = Feed {
        schema: SCHEMA.to_string(),
        generated_at: SENT,
        facts: Held::new(1).facts(&taken, SENT),
    };
    let text = serde_json::to_string(&feed).expect("to text");
    assert_eq!(parse(&text), Ok(feed));
}
