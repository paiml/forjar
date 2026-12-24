//! What the board holds of the full runs: their rows beside the state of main and the number
//! of red ones. Every name is invented.

use forjar_arbiter::feed::{Fact, Reading};
use forjar_arbiter::github::{repos, Full, FullRead, HeldAll, Main, Repo};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn named(specs: &[&str]) -> Vec<Repo> {
    repos(&specs.iter().map(|s| s.to_string()).collect::<Vec<_>>()).expect("good names")
}

fn said(red: Option<bool>, words: &str) -> FullRead {
    let said = words.to_string();
    FullRead::Said(Full { red, said })
}

fn value(facts: &BTreeMap<String, Fact>, name: &str) -> Reading {
    facts[name].value.clone()
}

fn measured(value: Value) -> Reading {
    Reading::Measured(value)
}

const A: &str = "demo-org/demo-a=full.yml#all tests";
const B: &str = "demo-org/demo-b=full.yml#all tests";

#[test]
fn a_red_full_run_is_seen_under_a_green_state() {
    let repos = named(&[A]);
    let mut held = HeldAll::new(1);
    let green = Main {
        red: Some(false),
        said: "green, 5m".to_string(),
    };
    held.mains.renew(&[Some(green)], 1000);
    let red = "red, 2d 0h ago, 40 behind";
    held.full.renew(&repos, &[said(Some(true), red)], 1000);
    let facts = held.facts(&repos, 1000);
    let rows: Vec<&str> = facts
        .keys()
        .map(String::as_str)
        .filter(|name| name.starts_with("main.demo-a."))
        .collect();
    assert_eq!(rows, ["main.demo-a.full", "main.demo-a.state"]);
    assert_eq!(value(&facts, "main.demo-a.full"), measured(json!(red)));
    let state = value(&facts, "main.demo-a.state");
    assert_eq!(state, measured(json!("green, 5m")));
    assert_eq!(value(&facts, "main.red"), measured(json!(0)));
    assert_eq!(value(&facts, "main.full_red"), measured(json!(1)));
}

#[test]
fn the_red_full_runs_are_counted_only_when_every_named_one_is_known() {
    let repos = named(&[A, B, "demo-org/demo-c"]);
    let mut held = HeldAll::new(3);
    let red = said(Some(true), "old: red, 9d 0h ago, 1 behind");
    let count = |held: &HeldAll, now| held.facts(&repos, now)["main.full_red"].clone();
    for unknown in [
        said(None, "old: green, 2d 0h ago, 0 behind"),
        FullRead::Nothing,
        FullRead::Unread,
    ] {
        let reads = [red.clone(), unknown, FullRead::Unread];
        held.full.renew(&repos, &reads, 1000);
        assert_eq!(count(&held, 1000).value, Reading::NotMeasured);
    }
    let green = said(Some(false), "green, 1h 0m ago, 0 behind");
    let reads = [red.clone(), green, FullRead::Unread];
    held.full.renew(&repos, &reads, 1000);
    // An old red is a red one; a repository that names no workflow has none to be red.
    assert_eq!(count(&held, 1000).value, measured(json!(1)));
    let facts = held.facts(&repos, 1000);
    assert_eq!(value(&facts, "main.demo-c.full"), Reading::NotMeasured);
    // A call that failed keeps what was read, with the time it was read.
    let reads = [FullRead::Unread, FullRead::Nothing, FullRead::Unread];
    held.full.renew(&repos, &reads, 1300);
    let facts = held.facts(&repos, 1300);
    let a = &facts["main.demo-a.full"];
    assert_eq!((a.measured_at, a.max_age_s), (1000, 900));
    assert_eq!(a.source, "github");
    // Runs that were read and say nothing take the old words away.
    assert_eq!(value(&facts, "main.demo-b.full"), Reading::NotMeasured);
    assert_eq!(count(&held, 1300).measured_at, 1000);
}

#[test]
fn without_a_workflow_nothing_is_counted() {
    let repos = named(&["demo-org/demo-a"]);
    let mut held = HeldAll::new(1);
    held.full.renew(&repos, &[FullRead::Unread], 1000);
    let facts = held.facts(&repos, 1000);
    assert_eq!(value(&facts, "main.full_red"), Reading::NotMeasured);
    assert_eq!(value(&facts, "main.demo-a.full"), Reading::NotMeasured);
}
