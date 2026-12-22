//! Choice routing of the local workflow runner: declaration order, `in` membership,
//! `equals` case, and the default taken when a field is missing.

use super::*;
use serde_json::json;
use std::collections::BTreeMap;

/// Executor for workflows whose steps never call a task.
struct NoTasks;

impl TaskExecutor for NoTasks {
    fn execute(&self, task: &str, _input: &Value, _attempt: u32) -> Result<Value, TaskError> {
        Err(TaskError::new("unused", task))
    }
}

fn branch(field: &str, predicate: ChoicePredicate, next: &str) -> ChoiceBranch {
    ChoiceBranch {
        field: field.into(),
        predicate,
        next: next.into(),
    }
}

/// One choice state `check` with the given branches and default `miss`.
fn route(branches: Vec<ChoiceBranch>) -> WorkflowDef {
    let mut states = BTreeMap::new();
    states.insert(
        "check".into(),
        WorkflowStep::Choice {
            branches,
            default: "miss".into(),
        },
    );
    for name in ["first", "second", "hit", "miss"] {
        states.insert(name.into(), WorkflowStep::Succeed);
    }
    WorkflowDef::new("route", "check", states)
}

/// The state a run moved to after the choice: `events[0]` is the choice, `events[1]` its target.
fn routed_to(wf: &WorkflowDef, input: Value) -> String {
    let outcome = run(wf, input, &NoTasks).expect("choice routes");
    outcome.history.events[1].state.clone()
}

#[test]
fn first_matching_branch_wins_in_declaration_order() {
    let wf = route(vec![
        branch("n", ChoicePredicate::Equals { value: json!(1) }, "first"),
        branch("n", ChoicePredicate::Present, "second"),
    ]);
    assert_eq!(routed_to(&wf, json!({ "n": 1 })), "first");
    assert_eq!(routed_to(&wf, json!({ "n": 2 })), "second");
}

#[test]
fn in_predicate_is_exact_membership_and_missing_field_takes_default() {
    let wf = route(vec![branch(
        "meta.kind",
        ChoicePredicate::In {
            values: vec![json!("pull_request"), json!("push")],
        },
        "hit",
    )]);
    assert_eq!(routed_to(&wf, json!({ "meta": { "kind": "push" } })), "hit");
    assert_eq!(
        routed_to(&wf, json!({ "meta": { "kind": "pull_request" } })),
        "hit"
    );
    // One character outside a listed value, on each side.
    assert_eq!(
        routed_to(&wf, json!({ "meta": { "kind": "pull_requests" } })),
        "miss"
    );
    assert_eq!(routed_to(&wf, json!({ "meta": { "kind": "pus" } })), "miss");
    assert_eq!(routed_to(&wf, json!({ "meta": {} })), "miss");
}

#[test]
fn equals_predicate_is_case_sensitive_and_missing_field_takes_default() {
    let wf = route(vec![branch(
        "tier",
        ChoicePredicate::Equals {
            value: json!("gold"),
        },
        "hit",
    )]);
    assert_eq!(routed_to(&wf, json!({ "tier": "gold" })), "hit");
    assert_eq!(routed_to(&wf, json!({ "tier": "Gold" })), "miss");
    assert_eq!(routed_to(&wf, json!({})), "miss");
}

#[test]
fn present_predicate_needs_the_full_dotted_path() {
    let wf = route(vec![branch("meta.tag", ChoicePredicate::Present, "hit")]);
    assert_eq!(routed_to(&wf, json!({ "meta": { "tag": "v1" } })), "hit");
    assert_eq!(routed_to(&wf, json!({ "meta": {} })), "miss");
    assert_eq!(routed_to(&wf, json!({ "tag": "v1" })), "miss");
}
