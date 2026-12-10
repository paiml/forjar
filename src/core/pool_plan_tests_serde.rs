//! Wire-format tests for the pool plan types (#894): JSON in, JSON out.

use super::*;

fn parse(json: &str) -> Result<Snapshot, serde_json::Error> {
    serde_json::from_str(json)
}

const SEAT: &str = r#"{"id":"s1","labels":"l","state":"idle","age_secs":1,"idle_secs":2}"#;

#[test]
fn a_full_snapshot_round_trips_its_fields() {
    let want = serde_json::json!({
        "queue": [{"labels": "a", "queued": 3, "oldest_age_secs": 9}],
        "seats": [
            {"id": "s1", "labels": "l", "state": "idle", "age_secs": 1, "idle_secs": 2},
            {"id": "s2", "labels": "m", "state": "busy", "age_secs": 5, "idle_secs": 0}
        ]
    });
    let s: Snapshot = serde_json::from_value(want.clone()).unwrap();
    assert_eq!(s.seats[0].state, SeatState::Idle);
    assert_eq!(s.seats[1].state, SeatState::Busy);
    let out = serde_json::to_value(&s).unwrap();
    assert_eq!(out, want);
    assert_eq!(serde_json::from_value::<Snapshot>(out).unwrap(), s);
}

#[test]
fn unknown_key_at_the_top_level_is_rejected_by_name() {
    let err = parse(r#"{"queue":[],"seats":[],"top_extra":1}"#)
        .unwrap_err()
        .to_string();
    assert!(err.contains("top_extra"), "{err}");
}

#[test]
fn unknown_key_inside_a_seat_is_rejected_by_name() {
    // The extra key comes first so the failure is about it, not about later fields.
    let json = SEAT.replacen('{', r#"{"seat_extra":1,"#, 1);
    let err = parse(&format!(r#"{{"queue":[],"seats":[{json}]}}"#))
        .unwrap_err()
        .to_string();
    assert!(err.contains("unknown field `seat_extra`"), "{err}");
}

#[test]
fn unknown_key_inside_a_queue_entry_is_rejected_by_name() {
    let q = r#"{"labels":"a","queued":1,"oldest_age_secs":1,"queue_extra":1}"#;
    let err = parse(&format!(r#"{{"queue":[{q}],"seats":[]}}"#))
        .unwrap_err()
        .to_string();
    assert!(err.contains("queue_extra"), "{err}");
}

#[test]
fn seat_state_accepts_only_lowercase_idle_and_busy() {
    let busy = SEAT.replace(r#""idle""#, r#""busy""#);
    assert!(parse(&format!(r#"{{"queue":[],"seats":[{busy}]}}"#)).is_ok());
    let bad = SEAT.replace(r#""idle""#, r#""Idle""#);
    assert!(parse(&format!(r#"{{"queue":[],"seats":[{bad}]}}"#)).is_err());
}

fn json_of(a: &Action) -> serde_json::Value {
    serde_json::to_value(a).unwrap()
}

#[test]
fn every_action_variant_serializes_with_a_snake_case_tag_and_fields() {
    let launch = Action::Launch {
        labels: "a".into(),
        count: 2,
        reason: "r1".into(),
    };
    let want = serde_json::json!({"action":"launch","labels":"a","count":2,"reason":"r1"});
    assert_eq!(json_of(&launch), want);
    let retire = Action::Retire {
        seat: "s".into(),
        reason: "r2".into(),
    };
    let want = serde_json::json!({"action":"retire","seat":"s","reason":"r2"});
    assert_eq!(json_of(&retire), want);
    let drain = Action::Drain {
        seat: "s".into(),
        reason: "r3".into(),
    };
    let want = serde_json::json!({"action":"drain","seat":"s","reason":"r3"});
    assert_eq!(json_of(&drain), want);
    let nothing = Action::Nothing {
        reason: "why".into(),
    };
    let want = serde_json::json!({"action":"nothing","reason":"why"});
    assert_eq!(json_of(&nothing), want);
}
