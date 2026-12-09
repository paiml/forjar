//! FJ-SERVERLESS-001 W04: strict-schema (deny_unknown_fields) tests for rendered AWS log/queue types.

use super::*;

#[test]
fn aws_log_queue_structs_deny_unknown_fields() {
    fn assert_strict<
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    >(
        item: &T,
        extra_key: &str,
    ) {
        let val = serde_json::to_value(item).expect("serialize");
        assert_eq!(
            serde_json::from_value::<T>(val.clone()).expect("roundtrip"),
            *item
        );
        let mut bad = val;
        bad[extra_key] = serde_json::json!(true);
        assert!(serde_json::from_value::<T>(bad)
            .unwrap_err()
            .to_string()
            .contains(extra_key));
    }

    let redrive = SqsRedrivePolicy {
        dead_letter_target: "dlq".into(),
        max_receive_count: 5,
    };
    assert_strict(
        &AwsLogGroup {
            log_group_name: "/forjar/x".into(),
            retention_in_days: 14,
            encryption: "kms".into(),
            tags: BTreeMap::from([("k".to_string(), "v".to_string())]),
        },
        "extra_log_group",
    );
    assert_strict(&redrive, "extra_redrive");
    assert_strict(
        &AwsSqsQueue {
            queue_name: "q".into(),
            deduplication: Some("messageGroup".into()),
            redrive_policy: Some(redrive),
            ..Default::default()
        },
        "extra_queue",
    );
}
