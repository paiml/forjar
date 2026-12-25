//! The state of each main: green or red, since when and the failing job. What is in doubt is
//! never green. Every name is invented.

use forjar_arbiter::feed::{parse, Fact, Feed, Reading, SCHEMA};
use forjar_arbiter::github::{mains, mains_args, repos, HeldMains, Main, Repo};
use serde_json::{json, Value};

/// When the query is sent: 2023-11-14T22:13:20Z.
const SENT: u64 = 1_700_000_000;

fn run(name: &str, status: &str, conclusion: Value) -> Value {
    json!({"name": name, "status": status, "conclusion": conclusion})
}

fn done(conclusion: &str) -> Value {
    run("demo-job", "COMPLETED", json!(conclusion))
}

fn open() -> Value {
    run("demo-slow", "IN_PROGRESS", Value::Null)
}

/// The list of the suites of these push runs, each with its status and conclusion.
fn runs_of(runs: Vec<(&str, Value)>) -> Value {
    let suite = |(status, conclusion): (&str, Value)| json!({"status": status, "conclusion": conclusion, "workflowRun": {"event": "push"}});
    let nodes: Vec<Value> = runs.into_iter().map(suite).collect();
    json!({"pageInfo": {"hasNextPage": false}, "nodes": nodes})
}

/// A commit made `ago` minutes before the query, with these checks.
fn commit(ago: u64, checks: Vec<Value>) -> Value {
    let at = SENT - ago * 60;
    // All times here are within the day of SENT.
    let day = at % 86_400;
    let at = format!(
        "2023-11-14T{:02}:{:02}:{:02}Z",
        day / 3600,
        day % 3600 / 60,
        day % 60
    );
    let sum = sum_of(&checks);
    let contexts = json!({"pageInfo": {"hasNextPage": false}, "nodes": checks});
    let runs = runs_of(vec![("COMPLETED", json!("SUCCESS"))]);
    let rollup = json!({"state": sum, "contexts": contexts});
    json!({"committedDate": at, "statusCheckRollup": rollup, "checkSuites": runs})
}

/// The sum GitHub would give over these checks, as far as these tests need it.
fn sum_of(checks: &[Value]) -> &'static str {
    let failed = checks.iter().any(|c| c["conclusion"] == "FAILURE");
    match checks.iter().any(|c| c["status"] != "COMPLETED") {
        _ if failed => "FAILURE",
        true => "PENDING",
        false => "SUCCESS",
    }
}

/// `commit` with the name `oid` and the first parent `parent`.
fn at(oid: &str, parent: &str, mut commit: Value) -> Value {
    commit["oid"] = json!(oid);
    commit["parents"] = json!({"nodes": [{"oid": parent}]});
    commit
}

fn green(ago: u64) -> Value {
    commit(ago, vec![done("SUCCESS")])
}

fn red(ago: u64) -> Value {
    commit(ago, vec![done("SUCCESS"), done("FAILURE")])
}

fn running(ago: u64) -> Value {
    commit(ago, vec![done("SUCCESS"), open()])
}

/// A repository with these commits, newest first. One without a name of its own is on the one
/// line of main, its first parent the next in the list.
fn repository(commits: Vec<Value>) -> Value {
    let line = |(i, commit): (usize, Value)| match commit.get("oid") {
        Some(_) => commit,
        None => at(&format!("demo-{i}"), &format!("demo-{}", i + 1), commit),
    };
    let commits: Vec<Value> = commits.into_iter().enumerate().map(line).collect();
    json!({"defaultBranchRef": {"target": {"history": {"nodes": commits}}}})
}

/// What is said of one repository with these commits, newest first.
fn said(commits: Vec<Value>) -> Option<String> {
    let answer = json!({"data": {"r0": repository(commits)}});
    let main = mains(&answer.to_string(), 1, SENT).remove(0);
    main.map(|m| {
        let colour = [
            ("red", Some(true)),
            ("green", Some(false)),
            ("unclear", None),
        ];
        let told = colour.iter().find(|c| m.said.starts_with(c.0));
        assert_eq!(told.map(|c| c.1), Some(m.red), "{}", m.said);
        m.said
    })
}

#[test]
fn a_red_main_does_not_hide_behind_a_newer_run() {
    let got = said(vec![running(1), red(5), green(65)]);
    assert_eq!(got.as_deref(), Some("red, running, 5m: demo-job"));
    let got = said(vec![running(1), green(125)]);
    assert_eq!(got.as_deref(), Some("green, running, over 2h 5m"));
}

#[test]
fn a_failed_check_is_red_while_others_still_run() {
    let commits = vec![commit(3, vec![open(), done("FAILURE")]), green(9)];
    assert_eq!(said(commits).as_deref(), Some("red, running, 3m: demo-job"));
}

#[test]
fn no_finished_commit_is_not_measured_never_green() {
    let queued = run("demo-job", "QUEUED", Value::Null);
    let pending = json!({"context": "demo-status", "state": "PENDING"});
    let bare = json!({"committedDate": "2023-11-14T22:00:00Z", "statusCheckRollup": null});
    let commits = vec![
        running(1),
        commit(2, vec![queued]),
        commit(3, vec![pending]),
        bare,
    ];
    assert_eq!(said(commits), None);
    assert_eq!(said(vec![]), None);
}

#[test]
fn a_check_that_judged_nothing_is_never_green() {
    let in_doubt = [
        vec![done("SUCCESS"), done("CANCELLED")],
        vec![done("SUCCESS"), done("STALE")],
        vec![done("SUCCESS"), done("A_NEW_WORD")],
        vec![done("SKIPPED"), done("NEUTRAL")],
        vec![],
    ];
    for checks in in_doubt {
        assert_eq!(said(vec![commit(1, checks.clone())]), None, "{checks:?}");
        let got = said(vec![commit(1, checks.clone()), green(7)]);
        let want = "unclear: newest not judged, older green since over 7m";
        assert_eq!(got.as_deref(), Some(want), "{checks:?}");
    }
    let beside = vec![done("SKIPPED"), done("NEUTRAL"), done("SUCCESS")];
    assert_eq!(
        said(vec![commit(4, beside)]).as_deref(),
        Some("green, over 4m")
    );
}

#[test]
fn since_is_the_oldest_commit_of_the_same_colour() {
    let commits = vec![
        red(10),
        running(20),
        red(30),
        commit(40, vec![]),
        red(50),
        green(60),
    ];
    assert_eq!(said(commits).as_deref(), Some("red, 50m: demo-job"));
    // 25 hours before the query is on the day before.
    let mut old = red(0);
    old["committedDate"] = json!("2023-11-13T21:13:20Z");
    let all_red = vec![red(10), old];
    assert_eq!(said(all_red).as_deref(), Some("red, over 1d 1h: demo-job"));
    let mut unreadable = green(9);
    unreadable["committedDate"] = json!("soon");
    assert_eq!(said(vec![unreadable]), None);
}

#[test]
fn the_job_is_the_first_failed_one_and_the_rest_are_counted() {
    let fails = |name: &str| run(name, "COMPLETED", json!("FAILURE"));
    let commits = vec![commit(
        1,
        vec![fails("demo-a"), done("SUCCESS"), fails("demo-b")],
    )];
    assert_eq!(said(commits).as_deref(), Some("red, over 1m: demo-a +1"));
    let long = "d".repeat(200);
    let got = said(vec![commit(1, vec![fails(&long)])]).expect("red");
    assert_eq!(got, format!("red, over 1m: {}", "d".repeat(60)));
}

/// The feed that holds what is said of a failed job of this name.
fn feed_of(job: &str) -> (String, Result<Feed, forjar_arbiter::feed::FeedError>) {
    let fails = run(job, "COMPLETED", json!("FAILURE"));
    let got = said(vec![commit(1, vec![fails])]).expect("red");
    let fact = Fact {
        value: Reading::Measured(json!(got)),
        measured_at: SENT,
        source: "github".into(),
        max_age_s: 120,
    };
    let feed = Feed {
        schema: SCHEMA.into(),
        generated_at: SENT,
        facts: [("main.demo-a.state".to_string(), fact)].into(),
    };
    (got, parse(&serde_json::to_string(&feed).expect("to text")))
}

#[test]
fn a_job_name_the_feed_would_refuse_is_withheld() {
    // The second is no address until its control character is replaced.
    for job in ["deploy for demo@example.com", "demo@example\u{1}.com"] {
        let (got, feed) = feed_of(job);
        assert_eq!(got, "red, over 1m: (name withheld)");
        assert!(feed.is_ok(), "{feed:?}");
    }
    assert_eq!(feed_of("demo\tjob").0, "red, over 1m: demo\u{fffd}job");
}

#[test]
fn a_repository_that_cannot_be_read_does_not_take_the_others() {
    let answer = json!({"data": {"r0": repository(vec![green(1)]), "r1": null},
        "errors": [{"type": "NOT_FOUND", "path": ["r1"]}]});
    let got = mains(&answer.to_string(), 2, SENT);
    let want = Main {
        red: Some(false),
        said: "green, over 1m".into(),
    };
    assert_eq!(got, [Some(want), None]);
    for text in ["", "{ half", r#"{"data": null}"#, r#"{"errors": [{}]}"#] {
        assert_eq!(mains(text, 2, SENT), [None, None], "{text}");
    }
}

#[test]
fn one_query_asks_every_repository_for_checks_and_nothing_private() {
    let two = repos(&["demo-org/demo-a".into(), "demo-org/demo-b".into()]).expect("names");
    let args = mains_args(&two);
    assert_eq!(args[..2], ["api", "graphql"]);
    let query = args.last().expect("a query");
    assert!(!query.contains("demo"), "{query}");
    for part in [
        "r0: repository",
        "r1: repository",
        "history(first: 10)",
        "contexts(first: 100)",
        "oid parents(first: 1) { nodes { oid } }",
        "checkSuites(first: 100) { pageInfo { hasNextPage } \
         nodes { databaseId createdAt status conclusion workflowRun { event } } }",
    ] {
        assert!(query.contains(part), "{part}: {query}");
    }
    for word in ["title", "author", "message", "body", "Url"] {
        assert!(!query.contains(word), "{word}");
    }
}

/// GitHub refuses a query with a bracket left open, and then no main is ever measured.
#[test]
fn the_query_closes_every_bracket_it_opens() {
    let args = mains_args(&two());
    let mut open = Vec::new();
    for c in args.last().expect("a query").chars() {
        match c {
            '{' => open.push('}'),
            '(' => open.push(')'),
            '}' | ')' => assert_eq!(open.pop(), Some(c)),
            _ => {}
        }
    }
    assert!(open.is_empty(), "left open: {open:?}");
}

fn two() -> Vec<Repo> {
    repos(&["demo-org/demo-a".into(), "demo-org/demo-b".into()]).expect("names")
}

/// The name, value and time of each fact.
fn told(held: &HeldMains, now: u64) -> Vec<(String, Value, u64)> {
    let facts = held.facts(&two(), now).into_iter();
    facts
        .map(|(name, f)| {
            assert_eq!((f.source.as_str(), f.max_age_s), ("github", 120));
            let value = match f.value {
                Reading::Measured(v) => v,
                Reading::NotMeasured => Value::Null,
            };
            (name, value, f.measured_at)
        })
        .collect()
}

fn main_is(red: bool, said: &str) -> Option<Main> {
    let (red, said) = (Some(red), said.to_string());
    Some(Main { red, said })
}

#[test]
fn an_unclear_main_is_told_but_not_counted() {
    let words = "unclear: newest not judged, older green since 9m";
    let unclear = Some(Main {
        red: None,
        said: words.into(),
    });
    let mut held = HeldMains::new(2);
    let green = main_is(false, "green, 3m");
    held.renew(&[green.clone(), green.clone()], SENT);
    held.renew(&[unclear, green], SENT + 30);
    let [a, b, sum] = ["main.demo-a.state", "main.demo-b.state", "main.red"].map(String::from);
    let want = vec![
        (a, json!(words), SENT + 30),
        (b, json!("green, 3m"), SENT + 30),
        (sum, json!(0), SENT),
    ];
    assert_eq!(told(&held, SENT + 31), want);
}

#[test]
fn a_main_not_read_keeps_its_words_and_time_and_the_sum_waits() {
    let [a, b, sum] = ["main.demo-a.state", "main.demo-b.state", "main.red"].map(String::from);
    let mut held = HeldMains::new(2);
    held.renew(&[main_is(true, "red, 1m: demo-job"), None], SENT);
    let want = vec![
        (a.clone(), json!("red, 1m: demo-job"), SENT),
        (b.clone(), Value::Null, SENT + 5),
        // One red is known, the other main not: at least one is red.
        (sum.clone(), json!("at least 1"), SENT),
    ];
    assert_eq!(told(&held, SENT + 5), want);
    let both = [
        main_is(true, "red, 2m: demo-job"),
        main_is(false, "green, 3m"),
    ];
    held.renew(&both, SENT + 30);
    held.renew(&[None, main_is(true, "red, 0m: demo-job")], SENT + 60);
    let want = vec![
        (a, json!("red, 2m: demo-job"), SENT + 30),
        (b, json!("red, 0m: demo-job"), SENT + 60),
        (sum, json!(1), SENT + 30),
    ];
    assert_eq!(told(&held, SENT + 61), want);
}

#[test]
fn a_failure_past_the_first_hundred_checks_of_the_newest_commit_reads_red() {
    let mut newest = commit(1, vec![done("SUCCESS"); 100]);
    newest["statusCheckRollup"]["state"] = json!("FAILURE");
    newest["statusCheckRollup"]["contexts"]["pageInfo"]["hasNextPage"] = json!(true);
    let got = said(vec![newest, green(9)]);
    assert_eq!(got.as_deref(), Some("red, 1m: (failed check not read)"));
}

/// A merge commit on top of main: the list also holds the commit of the merged branch, newer
/// than the main the merge went onto. Only first parents are main.
fn merged(merge: Value, branch: Value, before: Value) -> Vec<Value> {
    vec![
        at("demo-merge", "demo-before", merge),
        at("demo-branch", "demo-branch-base", branch),
        at("demo-before", "demo-old", before),
    ]
}

#[test]
fn a_commit_of_a_merged_branch_is_not_main() {
    let got = said(merged(running(1), green(5), red(30)));
    assert_eq!(got.as_deref(), Some("red, running, over 30m: demo-job"));
    let got = said(merged(green(1), red(5), green(30)));
    assert_eq!(got.as_deref(), Some("green, over 30m"));
    let got = said(merged(running(1), red(5), green(30)));
    assert_eq!(got.as_deref(), Some("green, running, over 30m"));
}

#[test]
fn main_ends_where_the_first_parent_cannot_be_followed() {
    // The first parent is not among the commits read.
    let far = |first: Value| {
        vec![
            at("demo-merge", "demo-far", first),
            at("demo-branch", "demo-base", red(5)),
        ]
    };
    assert_eq!(said(far(running(1))), None);
    assert_eq!(said(far(green(1))).as_deref(), Some("green, over 1m"));
    // The parents or the name cannot be read.
    let mut blind = running(1);
    blind["oid"] = json!("demo-blind");
    assert_eq!(said(vec![blind, red(5)]), None);
    let mut nameless = red(5);
    nameless["oid"] = Value::Null;
    let onto = at("demo-merge", "demo-far", running(1));
    assert_eq!(said(vec![onto, nameless]), None);
}

#[test]
fn an_unknown_sum_is_never_green() {
    for sum in [Value::Null, json!("A_NEW_WORD")] {
        let mut newest = green(1);
        newest["statusCheckRollup"]["state"] = sum;
        assert_eq!(said(vec![newest.clone()]), None);
        let got = said(vec![newest, red(9)]);
        let want = "red, newer unchecked, over 9m: demo-job";
        assert_eq!(got.as_deref(), Some(want));
    }
}

#[test]
fn a_green_below_a_commit_nobody_judged_is_unclear() {
    // Cut off at its time limit, as GitHub reports it.
    let cut = |ago| commit(ago, vec![done("SUCCESS"), done("CANCELLED")]);
    let cases = [
        (
            vec![cut(1), green(9)],
            "unclear: newest not judged, older green since over 9m",
        ),
        (
            vec![cut(1), green(9), red(125)],
            "unclear: newest not judged, older green since 9m",
        ),
        (
            vec![running(1), cut(3), green(125)],
            "unclear, running: newest not judged, older green since over 2h 5m",
        ),
        (
            vec![cut(1), red(9)],
            "red, newer unchecked, over 9m: demo-job",
        ),
    ];
    for (commits, want) in cases {
        assert_eq!(said(commits).as_deref(), Some(want));
    }
}

#[test]
fn a_run_that_waits_or_was_replaced_does_not_hide_an_older_red() {
    // Its own checks are green: the run that waits or was replaced has none.
    let with = |status, conclusion| {
        let mut newest = green(1);
        newest["checkSuites"] = runs_of(vec![(status, conclusion)]);
        said(vec![newest, red(9)])
    };
    let got = with("PENDING", Value::Null);
    assert_eq!(got.as_deref(), Some("red, running, over 9m: demo-job"));
    let got = with("COMPLETED", json!("CANCELLED"));
    let want = "red, newer unchecked, over 9m: demo-job";
    assert_eq!(got.as_deref(), Some(want));
}
