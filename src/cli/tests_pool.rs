//! Unit tests for `src/cli/pool.rs` (`forjar pool plan`, #894).

use super::pool::run_plan;
use crate::core::error::ErrorClass;
use crate::core::pool_plan::Caps;
use std::io::Cursor;

const CAPS: Caps = Caps {
    max_seats: 4,
    max_seats_per_labels: 2,
    max_launch_per_tick: 2,
    max_age_secs: 12 * 3600,
    idle_retire_secs: 600,
};

fn run(caps: &Caps, input: &str) -> (Result<(), crate::core::error::ForjarError>, String) {
    let mut out = Vec::new();
    let res = run_plan(caps, &mut Cursor::new(input.as_bytes().to_vec()), &mut out);
    (res, String::from_utf8(out).expect("utf8 output"))
}

#[test]
fn queued_job_with_no_seat_plans_one_launch() {
    let input = r#"{"queue":[{"labels":"Linux,X64","queued":1,"oldest_age_secs":400}],"seats":[]}"#;
    let (res, out) = run(&CAPS, input);
    res.expect("plan succeeds");
    let v: serde_json::Value = serde_json::from_str(&out).expect("json");
    assert_eq!(v[0]["action"], "launch");
    assert_eq!(v[0]["labels"], "linux,x64");
    assert_eq!(v[0]["count"], 1);
}

#[test]
fn idle_seat_past_idle_limit_with_empty_queue_plans_retire() {
    let input = r#"{"queue":[],"seats":[{"id":"s1","labels":"linux","state":"idle","age_secs":100,"idle_secs":900}]}"#;
    let (res, out) = run(&CAPS, input);
    res.expect("plan succeeds");
    let v: serde_json::Value = serde_json::from_str(&out).expect("json");
    assert_eq!(v[0]["action"], "retire");
    assert_eq!(v[0]["seat"], "s1");
}

#[test]
fn empty_snapshot_plans_nothing() {
    let (res, out) = run(&CAPS, r#"{"queue":[],"seats":[]}"#);
    res.expect("plan succeeds");
    let v: serde_json::Value = serde_json::from_str(&out).expect("json");
    assert_eq!(v[0]["action"], "nothing");
}

#[test]
fn unknown_snapshot_key_is_rejected_by_name() {
    let (res, out) = run(&CAPS, r#"{"queue":[],"seats":[],"bogus_key":1}"#);
    let err = res.expect_err("unknown key must fail");
    assert_eq!(err.class(), ErrorClass::Validation);
    assert!(err.to_string().contains("bogus_key"), "{err}");
    assert!(out.is_empty(), "nothing printed on failure");
}

#[test]
fn malformed_json_is_validation_not_panic() {
    let (res, _) = run(&CAPS, "not json");
    assert_eq!(res.expect_err("bad json").class(), ErrorClass::Validation);
}

#[test]
fn duplicate_seat_id_is_validation_and_prints_nothing() {
    let seat = r#"{"id":"s1","labels":"linux","state":"busy","age_secs":1,"idle_secs":0}"#;
    let input = format!(r#"{{"queue":[],"seats":[{seat},{seat}]}}"#);
    let (res, out) = run(&CAPS, &input);
    let err = res.expect_err("duplicate seat");
    assert_eq!(err.class(), ErrorClass::Validation);
    assert!(err.to_string().contains("duplicate seat id: s1"), "{err}");
    assert!(out.is_empty());
}
