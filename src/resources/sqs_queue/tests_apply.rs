//! `sqs_queue` apply script tests (create, convergence, absent/delete, tags, redrive/DLQ).

use super::tests::{res, run_logged_aws};
use super::*;

#[test]
fn apply_creates_a_missing_queue_with_its_attributes() {
    let (rc, log) = run_logged_aws(apply_script(&res()), "missing");
    assert_eq!(rc, 0, "{log}");
    assert!(
        log.contains("sqs create-queue --queue-name gh-agents"),
        "{log}"
    );
    assert!(log.contains("VisibilityTimeout=30"), "{log}");
    assert!(log.contains("MessageRetentionPeriod=345600"), "{log}");
    assert!(log.contains("ReceiveMessageWaitTimeSeconds=0"), "{log}");
}

#[test]
fn apply_on_a_converged_queue_makes_no_writes() {
    let (rc, log) = run_logged_aws(apply_script(&res()), "present");
    assert_eq!(rc, 0, "{log}");
    assert!(!log.contains("create-queue"), "{log}");
    assert!(!log.contains("set-queue-attributes"), "{log}");
}

#[test]
fn apply_absent_deletes_a_present_queue() {
    let mut r = res();
    r.state = Some("absent".into());
    let (rc, log) = run_logged_aws(apply_script(&r), "present");
    assert_eq!(rc, 0, "{log}");
    assert!(log.contains("sqs delete-queue --queue-url"), "{log}");
}

#[test]
fn apply_absent_on_a_missing_queue_makes_no_writes() {
    let mut r = res();
    r.state = Some("absent".into());
    let (rc, log) = run_logged_aws(apply_script(&r), "missing");
    assert_eq!(rc, 0, "{log}");
    assert!(!log.contains("delete-queue"), "{log}");
    assert!(log.contains("queue=gh-agents absent"), "{log}");
}

#[test]
fn create_passes_declared_tags_as_json() {
    let mut r = res();
    r.sqs.tags.insert("Owner".into(), "team a".into());
    let (rc, log) = run_logged_aws(apply_script(&r), "missing");
    assert_eq!(rc, 0, "{log}");
    assert!(log.contains(r#"--tags {"Owner":"team a"}"#), "{log}");
}

#[test]
fn present_queue_with_matching_tags_makes_no_writes() {
    let mut r = res();
    r.sqs.tags.insert("Owner".into(), "team a".into());
    let (rc, log) = run_logged_aws(apply_script(&r), "tags=team a");
    assert_eq!(rc, 0, "{log}");
    assert!(!log.contains("tag-queue"), "{log}");
    assert!(log.contains("queue=gh-agents unchanged"), "{log}");
}

#[test]
fn present_queue_with_a_drifted_tag_is_retagged_with_all_declared_tags() {
    let mut r = res();
    r.sqs.tags.insert("Owner".into(), "team a".into());
    let (rc, log) = run_logged_aws(apply_script(&r), "tags=team b");
    assert_eq!(rc, 0, "{log}");
    assert!(log.contains(r#"tag-queue --queue-url"#), "{log}");
    assert!(log.contains(r#"--tags {"Owner":"team a"}"#), "{log}");
    assert!(log.contains("queue=gh-agents changed=tags"), "{log}");
}

#[test]
fn hostile_tag_value_reaches_the_cli_as_one_escaped_json_string() {
    let mut r = res();
    r.sqs.tags.insert("K".into(), r#"a"b\c 'd'"#.into());
    let (rc, log) = run_logged_aws(apply_script(&r), "tags=other");
    assert_eq!(rc, 0, "{log}");
    let want = serde_json::to_string(&r.sqs.tags).unwrap();
    assert!(log.contains(&want), "want {want} in {log}");
}

#[test]
fn tag_read_failure_exits_two_and_writes_nothing() {
    let mut r = res();
    r.sqs.tags.insert("Owner".into(), "team a".into());
    let (rc, log) = run_logged_aws(apply_script(&r), "tags=FAIL");
    assert_eq!(rc, 2, "{log}");
    assert!(!log.contains("tag-queue"), "{log}");
    assert!(log.contains("tags-read-failed"), "{log}");
}

#[test]
fn create_with_a_dlq_sets_the_redrive_policy_from_the_dlq_arn() {
    let mut r = res();
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    let (rc, log) = run_logged_aws(apply_script(&r), "missing");
    assert_eq!(rc, 0, "{log}");
    assert!(log.contains("arn:aws:sqs:us-east-1:1:gh-dlq"), "{log}");
    assert!(log.contains("RedrivePolicy"), "{log}");
    assert!(log.contains("maxReceiveCount"), "{log}");
}

#[test]
fn present_queue_without_the_redrive_policy_gets_it_written() {
    let mut r = res();
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    let (rc, log) = run_logged_aws(apply_script(&r), "present");
    assert_eq!(rc, 0, "{log}");
    assert!(log.contains("set-queue-attributes"), "{log}");
    assert!(log.contains("maxReceiveCount"), "{log}");
    assert!(log.contains("queue=gh-agents changed=redrive"), "{log}");
}

#[test]
fn present_queue_with_a_matching_redrive_policy_makes_no_writes() {
    let mut r = res();
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    let (rc, log) = run_logged_aws(apply_script(&r), "redrive_match");
    assert_eq!(rc, 0, "{log}");
    assert!(!log.contains("set-queue-attributes"), "{log}");
    assert!(log.contains("queue=gh-agents unchanged"), "{log}");
}

#[test]
fn present_queue_redrive_read_failure_exits_two_and_writes_nothing() {
    let mut r = res();
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    let (rc, log) = run_logged_aws(apply_script(&r), "redrive_read_fail");
    assert_eq!(rc, 2, "{log}");
    assert!(!log.contains("set-queue-attributes"), "{log}");
    assert!(log.contains("redrive-read-failed"), "{log}");
}

#[test]
fn present_queue_redrive_write_failure_exits_two() {
    let mut r = res();
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    let (rc, log) = run_logged_aws(apply_script(&r), "set_fail");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("set-redrive-failed"), "{log}");
}

#[test]
fn create_with_a_redrive_write_failure_exits_two() {
    let mut r = res();
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    let (rc, log) = run_logged_aws(apply_script(&r), "missing_set_fail");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("create-queue"), "{log}");
    assert!(log.contains("set-redrive-failed"), "{log}");
}

#[test]
fn a_missing_dlq_exits_two_before_any_create_or_write() {
    let mut r = res();
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    let (rc, log) = run_logged_aws(apply_script(&r), "missing_dlq_missing");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("dlq-lookup-failed"), "{log}");
    assert!(
        log.contains("NonExistentQueue"),
        "aws stderr is shown: {log}"
    );
    assert!(!log.contains("create-queue"), "{log}");
    assert!(!log.contains("set-queue-attributes"), "{log}");
}

#[test]
fn a_missing_dlq_on_a_present_queue_exits_two_before_any_write() {
    let mut r = res();
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    let (rc, log) = run_logged_aws(apply_script(&r), "present_dlq_missing");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("dlq-lookup-failed"), "{log}");
    assert!(!log.contains("set-queue-attributes"), "{log}");
}

#[test]
fn drifted_attributes_and_tags_with_a_failing_redrive_read_write_nothing() {
    let mut r = res();
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    r.sqs.tags.insert("Owner".into(), "team a".into());
    let (rc, log) = run_logged_aws(apply_script(&r), "attrs_drift_redrive_read_fail");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("redrive-read-failed"), "{log}");
    assert!(!log.contains("set-queue-attributes"), "{log}");
    assert!(!log.contains("tag-queue"), "{log}");
}

#[test]
fn drifted_attributes_with_a_failing_tag_read_write_nothing() {
    let mut r = res();
    r.sqs.tags.insert("Owner".into(), "team a".into());
    let (rc, log) = run_logged_aws(apply_script(&r), "attrs_drift_tag_read_fail");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("tags-read-failed"), "{log}");
    assert!(!log.contains("set-queue-attributes"), "{log}");
    assert!(!log.contains("tag-queue"), "{log}");
}

#[test]
fn drifted_attributes_tags_and_redrive_are_all_read_before_the_first_write() {
    let mut r = res();
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    r.sqs.tags.insert("Owner".into(), "team a".into());
    let (rc, log) = run_logged_aws(apply_script(&r), "attrs_drift");
    assert_eq!(rc, 0, "{log}");
    let calls = &log[log.find("calls:").unwrap()..];
    let last_read = calls
        .rfind("list-queue-tags")
        .unwrap()
        .max(calls.find("--attribute-names RedrivePolicy").unwrap());
    let first_write = calls
        .find("set-queue-attributes")
        .unwrap()
        .min(calls.find("tag-queue").unwrap());
    assert!(
        first_write > last_read,
        "a write ran before a read: {calls}"
    );
    assert!(log.contains("queue=gh-agents changed=attributes"), "{log}");
}

#[test]
fn a_failed_dlq_arn_read_exits_two_before_any_write() {
    let mut r = res();
    r.sqs.dlq = Some("gh-dlq".into());
    r.sqs.max_receive = Some(5);
    let (rc, log) = run_logged_aws(apply_script(&r), "dlq_arn_fail");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("dlq-lookup-failed"), "{log}");
    assert!(!log.contains("set-queue-attributes"), "{log}");
    assert!(!log.contains("create-queue"), "{log}");
}

fn assert_zero_writes(log: &str) {
    for write_op in [
        "create-queue",
        "delete-queue",
        "set-queue-attributes",
        "tag-queue",
    ] {
        assert!(!log.contains(write_op), "unexpected {write_op} in:\n{log}");
    }
}

#[test]
fn apply_present_denied_lookup_exits_two_with_zero_writes() {
    let mut r = res();
    r.sqs.tags.insert("Owner".into(), "team a".into());
    let (rc, log) = run_logged_aws(apply_script(&r), "denied");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("queue-lookup-failed"), "{log}");
    assert_zero_writes(&log);
}

#[test]
fn apply_absent_denied_lookup_exits_two_with_zero_writes() {
    let mut r = res();
    r.state = Some("absent".into());
    let (rc, log) = run_logged_aws(apply_script(&r), "denied");
    assert_eq!(rc, 2, "{log}");
    assert!(log.contains("queue-lookup-failed"), "{log}");
    assert!(!log.contains("absent"), "{log}");
    assert_zero_writes(&log);
}

#[test]
fn apply_dot_spoof_exits_two_with_zero_writes() {
    let (rc_p, log_p) = run_logged_aws(apply_script(&res()), "dot_spoof");
    assert_eq!(rc_p, 2, "{log_p}");
    assert!(log_p.contains("queue-lookup-failed"), "{log_p}");
    assert_zero_writes(&log_p);

    let mut abs = res();
    abs.state = Some("absent".into());
    let (rc_a, log_a) = run_logged_aws(apply_script(&abs), "dot_spoof");
    assert_eq!(rc_a, 2, "{log_a}");
    assert!(log_a.contains("queue-lookup-failed"), "{log_a}");
    assert_zero_writes(&log_a);
}

#[test]
fn apply_fifo_creates_with_fifo_attribute_and_converges_without_writes() {
    let mut r = res();
    r.sqs.fifo = Some(true);
    r.sqs.queue = Some("gh-agents.fifo".into());
    let (rc_create, log_create) = run_logged_aws(apply_script(&r), "missing");
    assert_eq!(rc_create, 0, "{log_create}");
    assert!(
        log_create.contains("sqs create-queue --queue-name gh-agents.fifo"),
        "{log_create}"
    );
    assert!(log_create.contains("FifoQueue=true"), "{log_create}");
    assert!(
        log_create.contains("queue=gh-agents.fifo created"),
        "{log_create}"
    );

    let (rc_idem, log_idem) = run_logged_aws(apply_script(&r), "present");
    assert_eq!(rc_idem, 0, "{log_idem}");
    assert!(
        log_idem.contains("queue=gh-agents.fifo unchanged"),
        "{log_idem}"
    );
    assert_zero_writes(&log_idem);
}
