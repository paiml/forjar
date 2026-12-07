//! `sqs_queue` check script tests: absent handling, attribute/tag/redrive drift,
//! error classification, and FIFO queues.

use super::tests::{res, run_logged_aws};
use super::*;

fn absent_res() -> Resource {
    let mut r = res();
    r.state = Some("absent".into());
    r
}

fn fifo_res() -> Resource {
    let mut r = res();
    r.sqs.fifo = Some(true);
    r.sqs.queue = Some("gh-agents.fifo".into());
    r
}

#[test]
fn check_absent_converges_when_queue_is_missing() {
    let (rc, log) = run_logged_aws(check_script(&absent_res()), "missing");
    assert_eq!(rc, 0, "{log}");
    assert!(log.contains("queue=gh-agents present=no"), "{log}");
}

#[test]
fn check_absent_reports_drift_when_queue_exists() {
    let (rc, log) = run_logged_aws(check_script(&absent_res()), "present");
    assert_eq!(rc, 1, "{log}");
    assert!(log.contains("queue=gh-agents present=yes"), "{log}");
}

#[test]
fn check_absent_denied_lookup_exits_two_never_converged() {
    let (rc, log) = run_logged_aws(check_script(&absent_res()), "denied");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("queue-lookup-failed"), "{log}");
    assert!(!log.contains("present=no"), "{log}");
}

#[test]
fn check_absent_dot_spoof_exits_two_never_converged() {
    let (rc, log) = run_logged_aws(check_script(&absent_res()), "dot_spoof");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("queue-lookup-failed"), "{log}");
    assert!(!log.contains("present=no"), "{log}");
}

#[test]
fn check_present_drifted_attributes_exits_one() {
    let (rc, log) = run_logged_aws(check_script(&res()), "attrs_drift");
    assert_eq!(rc, 1, "{log}");
    assert!(log.contains("drifted=yes"), "{log}");
}

#[test]
fn check_present_matching_tags_converges_and_drifted_tag_exits_one() {
    let mut r = res();
    r.sqs.tags.insert("Owner".into(), "team a".into());
    let (rc_ok, log_ok) = run_logged_aws(check_script(&r), "tags=team a");
    assert_eq!(rc_ok, 0, "{log_ok}");
    assert!(!log_ok.contains("drifted=yes"), "{log_ok}");
    let (rc_drift, log_drift) = run_logged_aws(check_script(&r), "tags=team b");
    assert_eq!(rc_drift, 1, "{log_drift}");
    assert!(log_drift.contains("drifted=yes"), "{log_drift}");
}

#[test]
fn check_present_matching_redrive_converges_and_drifted_redrive_exits_one() {
    let mut r = res();
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    let (rc_ok, log_ok) = run_logged_aws(check_script(&r), "redrive_match");
    assert_eq!(rc_ok, 0, "{log_ok}");
    assert!(!log_ok.contains("drifted=yes"), "{log_ok}");
    let (rc_drift, log_drift) = run_logged_aws(check_script(&r), "present");
    assert_eq!(rc_drift, 1, "{log_drift}");
    assert!(log_drift.contains("drifted=yes"), "{log_drift}");
}

#[test]
fn check_present_aws_read_errors_exit_two() {
    let (rc, log) = run_logged_aws(check_script(&res()), "attrs_denied");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("queue-attributes-failed"), "{log}");

    let (rc, log) = run_logged_aws(check_script(&res()), "dot_spoof");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("queue-lookup-failed"), "{log}");
    assert!(!log.contains("present=no"), "{log}");

    let mut tagged = res();
    tagged.sqs.tags.insert("Owner".into(), "team a".into());
    let (rc, log) = run_logged_aws(check_script(&tagged), "tags=FAIL");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("tags-read-failed"), "{log}");

    let mut dlq = res();
    dlq.sqs.dlq = Some("gh-dlq".into());
    dlq.sqs.max_receive = Some(5);
    let (rc, log) = run_logged_aws(check_script(&dlq), "redrive_read_fail");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("redrive-read-failed"), "{log}");

    let (rc, log) = run_logged_aws(check_script(&dlq), "present_dlq_missing");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("dlq-lookup-failed"), "{log}");
}

#[test]
fn check_fifo_queue_converges_and_detects_missing_or_drift() {
    let mut r = fifo_res();
    r.sqs.dlq = Some("gh-dlq.fifo".into());
    r.sqs.max_receive = Some(5);
    let (rc, log) = run_logged_aws(check_script(&r), "redrive_match");
    assert_eq!(rc, 0, "{log}");
    assert!(
        log.contains("sqs get-queue-url --queue-name gh-agents.fifo"),
        "{log}"
    );
    assert!(log.contains("queue=gh-agents.fifo present=yes"), "{log}");

    let (rc_missing, log_missing) = run_logged_aws(check_script(&r), "missing");
    assert_eq!(rc_missing, 1, "{log_missing}");
    assert!(
        log_missing.contains("queue=gh-agents.fifo present=no"),
        "{log_missing}"
    );

    let (rc_drift, log_drift) = run_logged_aws(check_script(&r), "attrs_drift");
    assert_eq!(rc_drift, 1, "{log_drift}");
    assert!(log_drift.contains("drifted=yes"), "{log_drift}");
}
