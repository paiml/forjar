//! FJ-SERVERLESS-001 W18: strict-schema (deny_unknown_fields) tests for local workflow payload types.

use super::*;
use serde_json::json;
use std::collections::BTreeMap;

#[test]
fn workflow_structs_deny_unknown_fields() {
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
        bad[extra_key] = json!(true);
        assert!(serde_json::from_value::<T>(bad)
            .unwrap_err()
            .to_string()
            .contains(extra_key));
    }

    let event = HistoryEvent {
        step_index: 0,
        state: "s".into(),
        kind: StepKind::Pass,
        logical_time_s: 1,
        input_hash: "i".into(),
        output_hash: "o".into(),
        attempts: 1,
        status: EventStatus::Completed,
    };
    let history = ExecutionHistory {
        workflow_name: "wf".into(),
        events: vec![event.clone()],
        logical_time_s: 1,
    };
    let mut states = BTreeMap::new();
    states.insert("done".to_string(), WorkflowStep::Succeed);
    assert_strict(&TaskError::new("E", "boom"), "extra_task_error");
    assert_strict(&RetryPolicy::default(), "extra_retry");
    assert_strict(
        &ChoiceBranch {
            field: "f".into(),
            predicate: ChoicePredicate::Present,
            next: "n".into(),
        },
        "extra_branch",
    );
    assert_strict(&WorkflowDef::new("wf", "done", states), "extra_def");
    assert_strict(&event, "extra_event");
    assert_strict(&history, "extra_history");
    assert_strict(
        &ExecutionOutcome {
            output: json!({"ok": true}),
            history,
        },
        "extra_outcome",
    );
    assert_strict(
        &ReplayReport {
            steps_verified: 1,
            final_output: json!(null),
            logical_time_s: 1,
        },
        "extra_report",
    );
}
