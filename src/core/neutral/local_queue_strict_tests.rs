//! FJ-SERVERLESS-001 W16: strict-schema (deny_unknown_fields) tests for local queue payload types.

use super::*;

#[test]
fn queue_payload_structs_deny_unknown_fields() {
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

    let meta = DeadLetterMetadata {
        source_queue: "jobs".into(),
        original_message_id: "m1".into(),
        delivery_count: 3,
        moved_at_s: 9,
    };
    assert_strict(&QueueConfig::fifo("q"), "extra_config");
    assert_strict(&SendRequest::new("b").with_group("g"), "extra_request");
    assert_strict(
        &SendOutcome {
            message_id: "m1".into(),
            deduplicated: false,
        },
        "extra_send",
    );
    assert_strict(&meta, "extra_dlq_meta");
    assert_strict(
        &ReceivedMessage {
            message_id: "m1".into(),
            receipt_handle: "r".into(),
            body: "b".into(),
            group_id: None,
            receive_count: 1,
            enqueued_at_s: 1,
            visible_at_s: 2,
            dead_letter: Some(meta),
        },
        "extra_received",
    );
    assert_strict(
        &ReplayOutcome {
            replayed: 1,
            remaining_in_dlq: 0,
        },
        "extra_replay",
    );
    assert_strict(
        &QueueStats {
            ready: 1,
            in_flight: 0,
            total: 1,
        },
        "extra_stats",
    );
    assert_strict(
        &QueueSnapshot {
            ready_ids: vec!["m1".into()],
            in_flight_ids: vec![],
        },
        "extra_snapshot",
    );
}
