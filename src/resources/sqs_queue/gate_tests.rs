//! The generated `sqs_queue` scripts must pass the I8 gate exactly as the transport
//! runs it. A fake-`aws` test runs the script directly and never sees the gate.

use super::*;
use crate::core::types::{ResourceType, SqsSpec};

fn gate(script: &str) -> Result<(), String> {
    crate::core::purifier::validate_script(&crate::transport::strip_data_payloads(script))
}

/// Every phase of one declaration, present and absent.
fn assert_all_phases_pass(queue: &str, dlq: Option<&str>, tag_keys: &[&str]) {
    let mut r = Resource {
        resource_type: ResourceType::SqsQueue,
        sqs: SqsSpec {
            queue: Some(queue.into()),
            region: Some("us-east-1".into()),
            dlq: dlq.map(Into::into),
            max_receive: dlq.map(|_| 5),
            ..Default::default()
        },
        ..Default::default()
    };
    for k in tag_keys {
        r.sqs.tags.insert((*k).into(), "v".into());
    }
    spec_of(&r).expect("the declaration under test must be valid");
    for state in [None, Some("absent".to_string())] {
        r.state = state;
        for (phase, script) in [
            ("check", check_script(&r)),
            ("apply", apply_script(&r)),
            ("state_query", state_query_script(&r)),
        ] {
            let verdict = gate(&script);
            assert!(
                verdict.is_ok(),
                "{phase} of {queue} dlq={dlq:?} tags={tag_keys:?}: {verdict:?}\n{script}"
            );
        }
    }
}

#[test]
fn a_queue_with_a_redrive_policy_passes_the_gate() {
    assert_all_phases_pass("gh-agents", Some("gh-dlq"), &[]);
}

/// The lint reads names such as NAME, DIR or USER anywhere on a line as a hint of
/// external input, so declared text must not share a line with a file command.
#[test]
fn declared_names_and_tags_do_not_trip_the_gate() {
    assert_all_phases_pass("gh-agents", None, &["Name"]);
    assert_all_phases_pass(
        "user-file-dir",
        Some("input-path-dlq"),
        &["Name", "Owner:user", "dir/path"],
    );
}

#[test]
fn check_present_absent_and_fifo_with_adversarial_names_pass_the_gate() {
    let mut r = Resource {
        resource_type: ResourceType::SqsQueue,
        sqs: SqsSpec {
            queue: Some("user-file-dir.fifo".into()),
            region: Some("us-east-1".into()),
            fifo: Some(true),
            dlq: Some("input-path-dlq.fifo".into()),
            max_receive: Some(5),
            ..Default::default()
        },
        ..Default::default()
    };
    r.sqs.tags.insert("Name".into(), "a'b\"c\\d".into());
    r.sqs.tags.insert("dir/path".into(), "$(id)".into());
    spec_of(&r).expect("adversarial fifo declaration must be valid");
    for state in [None, Some("absent".to_string())] {
        r.state = state;
        for (phase, script) in [
            ("check", check_script(&r)),
            ("apply", apply_script(&r)),
            ("state_query", state_query_script(&r)),
        ] {
            let verdict = gate(&script);
            assert!(
                verdict.is_ok(),
                "{phase} state={:?} failed gate: {verdict:?}\n{script}",
                r.state
            );
        }
    }
}
