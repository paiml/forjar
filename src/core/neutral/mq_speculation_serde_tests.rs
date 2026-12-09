use super::*;

#[test]
fn speculative_batch_denies_unknown_fields() {
    let batch = SpeculativeBatch {
        batch_id: 1,
        parent_sha: "base0".into(),
        prs: vec![(10, "h10".into())],
        phase: BatchPhase::Testing,
        flake_retries: 0,
        invalidated: false,
        completed: false,
    };
    let val = serde_json::to_value(&batch).expect("serialize SpeculativeBatch");
    assert_eq!(
        serde_json::from_value::<SpeculativeBatch>(val.clone()).expect("valid roundtrip"),
        batch
    );
    let mut bad = val;
    bad["unexpected_batch_field"] = serde_json::json!(true);
    let err = serde_json::from_value::<SpeculativeBatch>(bad)
        .expect_err("unknown field on SpeculativeBatch must fail closed");
    assert!(
        err.to_string()
            .contains("unknown field `unexpected_batch_field`"),
        "unexpected error: {err}"
    );
}
