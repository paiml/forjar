//! The reader of the arbiter daemon's `prs.json`: two counts that never skip an entry they
//! cannot read, and nothing else of the file in the feed. Every name and number is invented.

mod temp_folder;

use forjar_arbiter::arbiter::{body, prs_facts, unreadable};
use forjar_arbiter::feed::{parse, Reading};
use serde_json::{json, Value};
use std::fs;
use temp_folder::Folder;

const NOW: u64 = 1_700_000_600;
/// `as_of` of the good file, 600 s before [`NOW`].
const AS_OF: u64 = 1_700_000_000;
const NAMES: [&str; 2] = ["prs.green_unmerged", "prs.red"];

fn pr(checks: &str, draft: bool, merge_state: &str) -> Value {
    json!({"repo": "planted-repo", "number": 7, "checks": checks, "draft": draft,
        "merge_state": merge_state, "title": "planted-title"})
}

/// Two green and clean entries, three red ones, and one of each that counts for neither.
fn good() -> Value {
    json!({
        "schema": "arbiter/latest-v1", "cmd": "planted-cmd", "as_of": "2023-11-14T22:13:20Z",
        "entity": {
            "schema": "arbiter/prs-v1", "org": "planted-org",
            "repos": [{"repo": "planted-repo"}],
            "summary": {"repos_unmeasured": 0, "note": "planted-note"},
            "prs": [
                pr("green", false, "CLEAN"), pr("green", false, "CLEAN"),
                pr("green", true, "CLEAN"), pr("green", false, "BLOCKED"),
                pr("green", false, "DIRTY"), pr("green", false, "UNSTABLE"),
                pr("pending", false, "CLEAN"), pr("planted-word", false, "CLEAN"),
                pr("red", false, "BLOCKED"), pr("red", true, "DIRTY"), pr("red", false, "CLEAN"),
            ]
        }
    })
}

/// The two values in the order of [`NAMES`], `None` for not measured.
fn values(text: &str) -> [Option<u64>; 2] {
    let facts = prs_facts(text, NOW);
    assert_eq!(facts.keys().collect::<Vec<_>>(), NAMES);
    NAMES.map(|n| match &facts[n].value {
        Reading::Measured(v) => Some(v.as_u64().expect("an integer")),
        Reading::NotMeasured => None,
    })
}

const ALL: [Option<u64>; 2] = [Some(2), Some(3)];
const NONE: [Option<u64>; 2] = [None; 2];

/// The good file with `pointer` set to `to`, or taken out when `to` is `None`.
fn planted(pointer: &str, to: Option<Value>) -> String {
    let mut file = good();
    let (parent, key) = pointer.rsplit_once('/').expect("a pointer");
    let map = file.pointer_mut(parent).and_then(Value::as_object_mut);
    let map = map.expect("an object");
    match to {
        Some(v) => map.insert(key.to_string(), v),
        None => map.remove(key),
    };
    file.to_string()
}

#[test]
fn a_good_file_gives_two_counts_dated_by_its_as_of() {
    let text = good().to_string();
    assert_eq!(values(&text), ALL);
    for fact in prs_facts(&text, NOW).values() {
        let got = (fact.measured_at, fact.max_age_s, fact.source.as_str());
        assert_eq!(got, (AS_OF, 1200, "arbiter-prs"));
    }
    let empty = planted("/entity/prs", Some(json!([])));
    assert_eq!(values(&empty), [Some(0), Some(0)]);
}

#[test]
fn a_count_that_cannot_read_one_entry_is_not_measured() {
    // Every entry is asked, also one that the other fields already leave out.
    let green = [None, ALL[1]];
    let cases = [
        ("checks", None, NONE),
        ("checks", Some(Value::Null), NONE),
        ("checks", Some(json!(1)), NONE),
        ("draft", None, green),
        ("draft", Some(json!("false")), green),
        ("merge_state", None, green),
        ("merge_state", Some(Value::Null), green),
    ];
    for (field, to, want) in cases {
        for at in [0, 8] {
            let text = planted(&format!("/entity/prs/{at}/{field}"), to.clone());
            assert_eq!(values(&text), want, "{at} {field} {to:?}");
        }
    }
    let mut file = good();
    let prs = file["entity"]["prs"].as_array_mut().expect("a list");
    prs.push(json!("planted-entry"));
    assert_eq!(values(&file.to_string()), NONE);
}

#[test]
fn an_unmeasured_repo_no_list_or_a_bad_envelope_measures_nothing() {
    let unmeasured = [
        None,
        Some(json!(1)),
        Some(json!(-1)),
        Some(json!(0.0)),
        Some(json!("0")),
        Some(Value::Null),
    ];
    let mut cases: Vec<String> = unmeasured
        .into_iter()
        .map(|to| planted("/entity/summary/repos_unmeasured", to))
        .collect();
    cases.extend([
        planted("/entity/summary", None),
        planted("/entity/prs", None),
        planted("/entity/prs", Some(json!({}))),
        planted("/entity/schema", Some(json!("arbiter/runners-v1"))),
        planted("/schema", None),
        planted("/as_of", None),
        planted("/entity", Some(json!([]))),
        String::new(),
        "[1]".to_string(),
        "7".to_string(),
    ]);
    for text in cases {
        assert_eq!(values(&text), NONE, "{text}");
    }
}

/// A fresh, empty state folder whose path holds the planted word.
fn folder(name: &str) -> Folder {
    Folder::new(&format!("planted-{name}"))
}

/// Which of the feed's facts for `dir` are measured, checked by our own parse.
fn measured(dir: &std::path::Path) -> Vec<String> {
    let text = body(dir, NOW).expect("a body");
    let feed = parse(&text).expect("our own parse");
    assert_eq!(feed.facts.len(), 6);
    assert!(!text.contains("planted"), "{text}");
    let known = |f: &forjar_arbiter::feed::Fact| f.value != Reading::NotMeasured;
    let names = feed.facts.iter().filter(|(_, f)| known(f));
    names.map(|(name, _)| name.clone()).collect()
}

#[test]
fn the_prs_file_greys_only_its_own_facts() {
    let dir = folder("prs");
    assert!(measured(&dir).is_empty(), "no file");
    fs::write(dir.join("prs.json"), good().to_string()).expect("write");
    assert_eq!(measured(&dir), NAMES);
    let runners = json!({"schema": "arbiter/latest-v1", "as_of": "2023-11-14T22:13:20Z",
        "entity": {"schema": "arbiter/runners-v1", "runners_busy": 1}});
    fs::write(dir.join("runners.json"), runners.to_string()).expect("write");
    fs::write(dir.join("prs.json"), "{ half").expect("write");
    assert_eq!(measured(&dir), ["runners.busy"]);
}

/// The counts of the good file with one more entry.
fn with(entry: Value) -> [Option<u64>; 2] {
    let mut file = good();
    let prs = file
        .pointer_mut("/entity/prs")
        .and_then(Value::as_array_mut);
    prs.expect("a list").push(entry);
    values(&file.to_string())
}

#[test]
fn a_green_entry_of_unknown_merge_state_leaves_green_not_measured() {
    for state in ["UNKNOWN", ""] {
        let got = with(pr("green", false, state));
        assert_eq!(got, [None, Some(3)], "{state:?}");
        // Neither a draft nor a red entry could count as green and unmerged.
        assert_eq!(with(pr("green", true, state)), ALL, "{state:?}");
        assert_eq!(with(pr("red", false, state)), [Some(2), Some(4)]);
        assert_eq!(with(pr("pending", false, state)), ALL, "{state:?}");
    }
    for state in ["BLOCKED", "BEHIND", "UNSTABLE", "DIRTY"] {
        assert_eq!(with(pr("green", false, state)), ALL, "{state}");
    }
}

#[test]
fn each_state_file_that_cannot_be_read_is_named_with_why() {
    let dir = Folder::new("demo-unreadable");
    fs::write(dir.join("prs.json"), [0xff]).expect("write");
    let why = unreadable(&dir);
    assert_eq!(why.len(), 2, "{why:?}");
    assert!(why[0].contains("runners.json") && why[0].contains("No such file"));
    assert!(why[1].contains("prs.json") && why[1].contains("not UTF-8"));
    fs::write(dir.join("prs.json"), "{}").expect("write");
    fs::write(dir.join("runners.json"), "{}").expect("write");
    assert_eq!(unreadable(&dir), Vec::<String>::new());
}
