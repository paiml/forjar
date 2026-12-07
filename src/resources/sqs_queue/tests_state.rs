//! The state query must see what apply converges: declared tags and the redrive policy.

use super::tests::{res, run_logged_aws};
use super::*;

/// The stdout of a state query, without the fake's call log.
fn stdout_of(log: &str) -> &str {
    &log[..log.find("\ncalls:").unwrap()]
}

fn query(r: &Resource, mode: &str) -> (i32, String) {
    run_logged_aws(state_query_script(r), mode)
}

fn tagged() -> Resource {
    let mut r = res();
    r.sqs.tags.insert("Owner".into(), "team a".into());
    r
}

fn redriven() -> Resource {
    let mut r = res();
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    r
}

const BASE: &str =
    "queue=gh-agents present=yes visibility_timeout_s=30 retention_s=345600 receive_wait_s=0\n";

#[test]
fn without_tags_or_dlq_the_output_is_unchanged_and_nothing_extra_is_read() {
    let (rc, log) = query(&res(), "present");
    assert_eq!(rc, 0, "{log}");
    assert_eq!(stdout_of(&log), BASE, "{log}");
    assert!(!log.contains("list-queue-tags"), "{log}");
    assert!(!log.contains("RedrivePolicy"), "{log}");
}

#[test]
fn an_out_of_band_tag_change_changes_the_state() {
    let (rc, a) = query(&tagged(), "tags=team a");
    assert_eq!(rc, 0, "{a}");
    assert_eq!(stdout_of(&a), format!("{BASE}tag:Owner=team a\n"), "{a}");
    let (_, b) = query(&tagged(), "tags=team b");
    assert_ne!(stdout_of(&a), stdout_of(&b));
}

#[test]
fn a_live_tag_value_with_backslashes_is_reported_literally() {
    let (rc, log) = query(&tagged(), r"tags=a\nb\c");
    assert_eq!(rc, 0, "{log}");
    assert!(stdout_of(&log).contains(r"tag:Owner=a\nb\c"), "{log}");
}

#[test]
fn an_out_of_band_redrive_change_changes_the_state() {
    let (rc, a) = query(&redriven(), "redrive_match");
    assert_eq!(rc, 0, "{a}");
    assert!(stdout_of(&a).contains(r#""maxReceiveCount":5"#), "{a}");
    let (rc, b) = query(&redriven(), "present");
    assert_eq!(rc, 0, "{b}");
    assert_eq!(stdout_of(&b), format!("{BASE}redrive=None\n"), "{b}");
}

#[test]
fn a_failed_tag_read_is_an_error_never_present() {
    let (rc, log) = query(&tagged(), "tags=FAIL");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("tags-read-failed"), "{log}");
    assert!(!log.contains("present=yes"), "{log}");
}

#[test]
fn a_failed_redrive_read_is_an_error_never_present() {
    let (rc, log) = query(&redriven(), "redrive_read_fail");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("redrive-read-failed"), "{log}");
    assert!(!log.contains("present=yes"), "{log}");
}

#[test]
fn the_state_query_with_tags_and_a_dlq_survives_the_i8_gate() {
    let mut r = redriven();
    r.sqs.tags.insert("Owner".into(), "team a".into());
    let script = state_query_script(&r);
    if let Err(e) = crate::core::purifier::validate_script(&script) {
        panic!("the gate rejects the state query: {e}\n{script}");
    }
}
