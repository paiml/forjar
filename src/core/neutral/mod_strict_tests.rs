//! FJ-SERVERLESS-001 W02: strict-schema (deny_unknown_fields) tests for the provider-neutral core types.

use super::*;

fn assert_strict<T: Serialize + serde::de::DeserializeOwned + PartialEq + fmt::Debug>(
    item: &T,
    ptr: &str,
    extra_key: &str,
) {
    let val = serde_json::to_value(item).expect("serialize");
    assert_eq!(serde_json::from_value::<T>(val.clone()).expect("rt"), *item);
    let mut bad = val;
    let obj = if ptr.is_empty() {
        &mut bad
    } else {
        bad.pointer_mut(ptr).expect("nested object")
    };
    obj[extra_key] = serde_json::json!(true);
    let err = serde_json::from_value::<T>(bad).unwrap_err();
    assert!(err.to_string().contains(extra_key), "{err}");
}

#[test]
fn neutral_core_structs_round_trip_and_reject_unknown_fields() {
    let rendered = RenderedResource {
        kind: "aws_log_group".into(),
        id: "logs".into(),
        body: serde_json::json!({"retention_in_days": 14}),
    };
    assert_strict(&rendered, "", "extra_rendered");
    let resource = NeutralResource {
        id: "logs".into(),
        spec: NeutralSpec::LogSink(LogSinkSpec::default()),
    };
    assert_strict(&resource, "", "extra_resource");
    assert_strict(&resource, "/spec", "extra_spec_nested");
    assert_strict(
        &ObservedState {
            state_hash: "h".into(),
            attributes: serde_json::json!({"a": 1}),
        },
        "",
        "extra_observed",
    );
    let plan = ProviderPlan {
        action: PlanAction::Create,
        rendered: vec![rendered],
        desired_hash: "d".into(),
        observed_hash: None,
    };
    assert_strict(&plan, "", "extra_plan");
    assert_strict(&plan, "/rendered/0", "extra_plan_rendered");
    assert_strict(
        &ApplyOutcome {
            action: PlanAction::Create,
            state_hash: "h".into(),
            writes: 2,
        },
        "",
        "extra_outcome",
    );
}
