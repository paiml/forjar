//! Wire-format tests for the pool plan types (#894): JSON in, JSON out.

use super::*;

fn parse(json: &str) -> Result<Snapshot, String> {
    serde_json::from_str(json).map_err(|e| e.to_string())
}

const SEAT: &str = r#"{"id":"s1","labels":"l","state":"idle","age_secs":1,"idle_secs":2}"#;

#[test]
fn a_full_snapshot_round_trips_its_fields() {
    let json = format!(
        r#"{{"queue":[{{"labels":"a","queued":3,"oldest_age_secs":9}}],"seats":[{SEAT}]}}"#
    );
    let s = parse(&json).unwrap();
    assert_eq!(s.queue[0].queued, 3);
    assert_eq!(s.queue[0].oldest_age_secs, 9);
    assert_eq!(s.seats[0].id, "s1");
    assert_eq!(s.seats[0].state, SeatState::Idle);
    assert_eq!((s.seats[0].age_secs, s.seats[0].idle_secs), (1, 2));
}

#[test]
fn unknown_key_at_the_top_level_is_rejected_by_name() {
    let err = parse(r#"{"queue":[],"seats":[],"top_extra":1}"#).unwrap_err();
    assert!(err.contains("top_extra"), "{err}");
}

#[test]
fn unknown_key_inside_a_seat_is_rejected_by_name() {
    let json = SEAT.replace('}', r#","seat_extra":1}"#);
    let err = parse(&format!(r#"{{"queue":[],"seats":[{json}]}}"#)).unwrap_err();
    assert!(err.contains("seat_extra"), "{err}");
}

#[test]
fn unknown_key_inside_a_queue_entry_is_rejected_by_name() {
    let q = r#"{"labels":"a","queued":1,"oldest_age_secs":1,"queue_extra":1}"#;
    let err = parse(&format!(r#"{{"queue":[{q}],"seats":[]}}"#)).unwrap_err();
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
        reason: "r".into(),
    };
    let v = json_of(&launch);
    assert_eq!(
        (v["action"].as_str(), v["count"].as_u64()),
        (Some("launch"), Some(2))
    );
    assert_eq!(v["labels"], "a");
    let retire = Action::Retire {
        seat: "s".into(),
        reason: "r".into(),
    };
    assert_eq!(json_of(&retire)["action"], "retire");
    let drain = Action::Drain {
        seat: "s".into(),
        reason: "r".into(),
    };
    let v = json_of(&drain);
    assert_eq!(
        (v["action"].as_str(), v["seat"].as_str()),
        (Some("drain"), Some("s"))
    );
    let nothing = Action::Nothing {
        reason: "why".into(),
    };
    let v = json_of(&nothing);
    assert_eq!(
        (v["action"].as_str(), v["reason"].as_str()),
        (Some("nothing"), Some("why"))
    );
}
