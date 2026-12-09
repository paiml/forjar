//! Unit tests for FJ-SERVERLESS-001 W18 local workflow runner, history, and replay.

use super::*;
use crate::core::error::{ErrorClass, ForjarError};
use serde_json::json;
use std::cell::RefCell;

/// Deterministic fake [`TaskExecutor`] keyed by task name and attempt number.
#[derive(Default)]
struct FakeTaskExecutor {
    responses: BTreeMap<String, Vec<Result<Value, TaskError>>>,
    calls: RefCell<Vec<(String, u32)>>,
}

impl FakeTaskExecutor {
    fn on_task(mut self, task: &str, results: Vec<Result<Value, TaskError>>) -> Self {
        self.responses.insert(task.into(), results);
        self
    }

    fn recorded_calls(&self) -> Vec<(String, u32)> {
        self.calls.borrow().clone()
    }
}

impl TaskExecutor for FakeTaskExecutor {
    fn execute(&self, task: &str, input: &Value, attempt: u32) -> Result<Value, TaskError> {
        self.calls.borrow_mut().push((task.into(), attempt));
        let Some(seq) = self.responses.get(task) else {
            return Err(TaskError::new("unregistered_task", task));
        };
        let idx = usize::try_from(attempt.saturating_sub(1)).unwrap_or(0);
        match seq.get(idx).or_else(|| seq.last()) {
            Some(Ok(v)) => Ok(json!({ "input": input, "result": v })),
            Some(Err(e)) => Err(e.clone()),
            None => Err(TaskError::new("empty_response", task)),
        }
    }
}

fn pipeline_workflow() -> WorkflowDef {
    let mut states = BTreeMap::new();
    states.insert(
        "prepare".into(),
        WorkflowStep::Pass {
            result: Some(json!({ "event": "pull_request", "repo": "paiml/forjar", "pr": 42 })),
            next: Some("route".into()),
        },
    );
    states.insert(
        "route".into(),
        WorkflowStep::Choice {
            branches: vec![ChoiceBranch {
                field: "$.event".into(),
                predicate: ChoicePredicate::In {
                    values: vec![json!("pull_request"), json!("push")],
                },
                next: "cooldown".into(),
            }],
            default: "drop".into(),
        },
    );
    states.insert(
        "cooldown".into(),
        WorkflowStep::Wait {
            seconds: 15,
            next: Some("dispatch".into()),
        },
    );
    states.insert(
        "dispatch".into(),
        WorkflowStep::Task {
            task: "queue_send".into(),
            retry: RetryPolicy {
                max_attempts: 3,
                interval_s: 2,
            },
            catch: Some("to_dlq".into()),
            next: Some("done".into()),
        },
    );
    states.insert(
        "to_dlq".into(),
        WorkflowStep::Task {
            task: "dlq_send".into(),
            retry: RetryPolicy::default(),
            catch: None,
            next: Some("done".into()),
        },
    );
    states.insert("drop".into(), WorkflowStep::Succeed);
    states.insert("done".into(), WorkflowStep::Succeed);
    WorkflowDef::new("webhook-router", "prepare", states)
}

#[test]
fn happy_path_pass_choice_wait_task_succeed() {
    let wf = pipeline_workflow();
    let exec =
        FakeTaskExecutor::default().on_task("queue_send", vec![Ok(json!({ "queued": true }))]);

    let outcome = run(&wf, json!({ "raw": 1 }), &exec).expect("happy path succeeds");
    assert_eq!(outcome.history.workflow_name, "webhook-router");
    assert_eq!(outcome.history.logical_time_s, 15);
    let names: Vec<&str> = outcome
        .history
        .events
        .iter()
        .map(|e| e.state.as_str())
        .collect();
    assert_eq!(
        names,
        vec!["prepare", "route", "cooldown", "dispatch", "done"]
    );
    let kinds: Vec<StepKind> = outcome.history.events.iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        vec![
            StepKind::Pass,
            StepKind::Choice,
            StepKind::Wait,
            StepKind::Task,
            StepKind::Succeed,
        ]
    );
    assert_eq!(outcome.output["result"]["queued"], json!(true));
    assert_eq!(exec.recorded_calls(), vec![("queue_send".into(), 1)]);
}

#[test]
fn choice_default_branch_and_equals_present_predicates() {
    let mut states = BTreeMap::new();
    states.insert(
        "check".into(),
        WorkflowStep::Choice {
            branches: vec![
                ChoiceBranch {
                    field: "meta.priority".into(),
                    predicate: ChoicePredicate::Equals {
                        value: json!("hotfix"),
                    },
                    next: "fast".into(),
                },
                ChoiceBranch {
                    field: "meta.tag".into(),
                    predicate: ChoicePredicate::Present,
                    next: "tagged".into(),
                },
            ],
            default: "normal".into(),
        },
    );
    states.insert("fast".into(), WorkflowStep::Succeed);
    states.insert("tagged".into(), WorkflowStep::Succeed);
    states.insert("normal".into(), WorkflowStep::Succeed);
    let wf = WorkflowDef::new("choice-test", "check", states);
    let exec = FakeTaskExecutor::default();

    let r1 = run(&wf, json!({ "meta": { "priority": "hotfix" } }), &exec).expect("hotfix");
    assert_eq!(r1.history.events[1].state, "fast");

    let r2 = run(&wf, json!({ "meta": { "tag": "v1" } }), &exec).expect("tagged");
    assert_eq!(r2.history.events[1].state, "tagged");

    let r3 = run(&wf, json!({ "meta": {} }), &exec).expect("default");
    assert_eq!(r3.history.events[1].state, "normal");
}

#[test]
fn task_retry_succeeds_on_second_attempt_with_logical_clock() {
    let wf = pipeline_workflow();
    let exec = FakeTaskExecutor::default().on_task(
        "queue_send",
        vec![
            Err(TaskError::new("transient", "timeout")),
            Ok(json!({ "queued": "attempt-2" })),
        ],
    );

    let outcome = run(&wf, json!({}), &exec).expect("retry succeeds on attempt 2");
    assert_eq!(outcome.history.logical_time_s, 17);
    let task_ev = &outcome.history.events[3];
    assert_eq!(task_ev.state, "dispatch");
    assert_eq!(task_ev.attempts, 2);
    assert_eq!(task_ev.status, EventStatus::Completed);
    assert_eq!(
        exec.recorded_calls(),
        vec![("queue_send".into(), 1), ("queue_send".into(), 2)]
    );
}

#[test]
fn task_retry_exhaustion_triggers_catch_fallback() {
    let wf = pipeline_workflow();
    let exec = FakeTaskExecutor::default()
        .on_task(
            "queue_send",
            vec![Err(TaskError::new("throttled", "rate limit"))],
        )
        .on_task("dlq_send", vec![Ok(json!({ "dead_lettered": true }))]);

    let outcome = run(&wf, json!({}), &exec).expect("catch handles exhaustion");
    // 15s wait + 2 retry intervals (2s each) = 19s
    assert_eq!(outcome.history.logical_time_s, 19);
    let names: Vec<&str> = outcome
        .history
        .events
        .iter()
        .map(|e| e.state.as_str())
        .collect();
    assert_eq!(
        names,
        vec!["prepare", "route", "cooldown", "dispatch", "to_dlq", "done"]
    );
    assert_eq!(outcome.history.events[3].status, EventStatus::Caught);
    assert_eq!(outcome.history.events[3].attempts, 3);
    assert_eq!(outcome.output["result"]["dead_lettered"], json!(true));
    assert_eq!(outcome.output["input"]["error"], json!("throttled"));
}

#[test]
fn task_exhaustion_without_catch_and_fail_state_return_typed_errors() {
    let mut states = BTreeMap::new();
    states.insert(
        "work".into(),
        WorkflowStep::Task {
            task: "explode".into(),
            retry: RetryPolicy {
                max_attempts: 2,
                interval_s: 1,
            },
            catch: None,
            next: None,
        },
    );
    let wf = WorkflowDef::new("no-catch", "work", states);
    let exec =
        FakeTaskExecutor::default().on_task("explode", vec![Err(TaskError::new("boom", "fatal"))]);

    let err = run(&wf, json!({}), &exec).expect_err("must fail without catch");
    assert!(matches!(
        err,
        WorkflowError::TaskFailed {
            attempts: 2,
            ref task,
            ..
        } if task == "explode"
    ));
    assert_eq!(ForjarError::from(err).class(), ErrorClass::Other);

    let mut fail_states = BTreeMap::new();
    fail_states.insert(
        "abort".into(),
        WorkflowStep::Fail {
            error: "PolicyDenied".into(),
            cause: "missing signature".into(),
        },
    );
    let fail_wf = WorkflowDef::new("fail-wf", "abort", fail_states);
    let ferr = run(&fail_wf, json!({}), &exec).expect_err("fail state errors");
    assert!(matches!(
        ferr,
        WorkflowError::WorkflowFailed { ref error, .. } if error == "PolicyDenied"
    ));
    assert!(ferr.to_string().contains("missing signature"));
}

#[test]
fn cycle_hits_max_steps_and_invalid_definitions_refused() {
    let mut cycle_states = BTreeMap::new();
    cycle_states.insert(
        "a".into(),
        WorkflowStep::Pass {
            result: None,
            next: Some("b".into()),
        },
    );
    cycle_states.insert(
        "b".into(),
        WorkflowStep::Pass {
            result: None,
            next: Some("a".into()),
        },
    );
    let mut cycle_wf = WorkflowDef::new("loop", "a", cycle_states);
    cycle_wf.max_steps = 5;
    let exec = FakeTaskExecutor::default();
    let err = run(&cycle_wf, json!({}), &exec).expect_err("cycle bounded");
    assert!(matches!(
        err,
        WorkflowError::StepLimitExceeded { max_steps: 5, .. }
    ));

    // Empty states
    let empty = WorkflowDef::new("empty", "start", BTreeMap::new());
    let e1 = empty.validate().expect_err("empty states");
    assert!(matches!(e1, WorkflowError::InvalidDefinition(_)));
    assert_eq!(ForjarError::from(e1).class(), ErrorClass::Validation);

    // Missing start state
    let mut one = BTreeMap::new();
    one.insert("ok".into(), WorkflowStep::Succeed);
    let bad_start = WorkflowDef::new("bad-start", "missing", one);
    assert!(matches!(
        bad_start.validate().expect_err("missing start"),
        WorkflowError::UnknownState(ref s) if s == "missing"
    ));

    // Unknown transition target
    let mut dangling = BTreeMap::new();
    dangling.insert(
        "start".into(),
        WorkflowStep::Wait {
            seconds: 1,
            next: Some("ghost".into()),
        },
    );
    let bad_next = WorkflowDef::new("bad-next", "start", dangling);
    assert!(matches!(
        bad_next.validate().expect_err("unknown next"),
        WorkflowError::UnknownState(ref s) if s == "ghost"
    ));

    // Zero retry max_attempts
    let mut bad_retry = BTreeMap::new();
    bad_retry.insert(
        "t".into(),
        WorkflowStep::Task {
            task: "op".into(),
            retry: RetryPolicy {
                max_attempts: 0,
                interval_s: 0,
            },
            catch: None,
            next: None,
        },
    );
    assert!(matches!(
        WorkflowDef::new("zero-retry", "t", bad_retry).validate(),
        Err(WorkflowError::InvalidDefinition(_))
    ));
}

#[test]
fn replay_succeeds_on_matching_history() {
    let wf = pipeline_workflow();
    let exec1 =
        FakeTaskExecutor::default().on_task("queue_send", vec![Ok(json!({ "id": "msg-1" }))]);
    let outcome = run(&wf, json!({ "seed": 7 }), &exec1).expect("initial run");

    let exec2 =
        FakeTaskExecutor::default().on_task("queue_send", vec![Ok(json!({ "id": "msg-1" }))]);
    let report =
        replay(&wf, json!({ "seed": 7 }), &outcome.history, &exec2).expect("replay matches");
    assert_eq!(report.steps_verified, 5);
    assert_eq!(report.final_output, outcome.output);
    assert_eq!(report.logical_time_s, 15);
}

#[test]
fn replay_detects_state_branch_and_output_divergence() {
    let wf = pipeline_workflow();
    let exec_orig =
        FakeTaskExecutor::default().on_task("queue_send", vec![Ok(json!({ "id": "msg-1" }))]);
    let outcome = run(&wf, json!({ "seed": 7 }), &exec_orig).expect("initial run");

    // 1. Task output diverges at step 3 (dispatch)
    let exec_diff =
        FakeTaskExecutor::default().on_task("queue_send", vec![Ok(json!({ "id": "msg-CHANGED" }))]);
    let err_out = replay(&wf, json!({ "seed": 7 }), &outcome.history, &exec_diff)
        .expect_err("output divergence");
    assert!(matches!(
        err_out,
        WorkflowError::Divergence { step_index: 3, ref expected, ref actual }
            if expected.starts_with("output_hash") && actual.starts_with("output_hash")
    ));

    // 2. Branch change: Pass outputs an unmatched event -> route chooses "drop" instead of "cooldown" at step 2
    let mut wf_branch = pipeline_workflow();
    wf_branch.states.insert(
        "prepare".into(),
        WorkflowStep::Pass {
            result: Some(json!({ "event": "unknown_event" })),
            next: Some("route".into()),
        },
    );
    let err_pass = replay(
        &wf_branch,
        json!({ "seed": 7 }),
        &outcome.history,
        &exec_orig,
    )
    .expect_err("pass output divergence at step 0");
    assert!(matches!(
        err_pass,
        WorkflowError::Divergence { step_index: 0, .. }
    ));

    // 3. Choice branch rewired directly: diverges on state name at step 2
    let mut wf_rewired = pipeline_workflow();
    wf_rewired.states.insert(
        "route".into(),
        WorkflowStep::Choice {
            branches: vec![ChoiceBranch {
                field: "$.event".into(),
                predicate: ChoicePredicate::In {
                    values: vec![json!("pull_request")],
                },
                next: "drop".into(),
            }],
            default: "drop".into(),
        },
    );
    let err_state = replay(
        &wf_rewired,
        json!({ "seed": 7 }),
        &outcome.history,
        &exec_orig,
    )
    .expect_err("state name divergence at step 2");
    assert!(matches!(
        err_state,
        WorkflowError::Divergence {
            step_index: 2,
            ref expected,
            ref actual,
        } if expected.contains("cooldown") && actual.contains("drop")
    ));

    // 4. Truncated history triggers divergence when workflow has extra steps
    let mut short_history = outcome.history.clone();
    short_history.events.truncate(2);
    let err_len = replay(&wf, json!({ "seed": 7 }), &short_history, &exec_orig)
        .expect_err("extra step divergence");
    assert!(matches!(
        err_len,
        WorkflowError::Divergence { step_index: 2, .. }
    ));

    // 5. Workflow name, input hash, kind, attempts, logical_time_s, early termination & task failure
    let mut bad_name = outcome.history.clone();
    bad_name.workflow_name = "other".into();
    assert!(matches!(
        replay(&wf, json!({ "seed": 7 }), &bad_name, &exec_orig),
        Err(WorkflowError::Divergence { step_index: 0, .. })
    ));
    assert!(matches!(
        replay(&wf, json!({ "seed": 99 }), &outcome.history, &exec_orig),
        Err(WorkflowError::Divergence { step_index: 0, .. })
    ));
    let mut bad_kind = outcome.history.clone();
    bad_kind.events[1].kind = StepKind::Pass;
    assert!(matches!(
        replay(&wf, json!({ "seed": 7 }), &bad_kind, &exec_orig),
        Err(WorkflowError::Divergence { step_index: 1, .. })
    ));
    let mut bad_att = outcome.history.clone();
    bad_att.events[3].attempts = 9;
    assert!(matches!(
        replay(&wf, json!({ "seed": 7 }), &bad_att, &exec_orig),
        Err(WorkflowError::Divergence { step_index: 3, .. })
    ));
    let mut bad_clock = outcome.history.clone();
    bad_clock.logical_time_s = 999;
    assert!(matches!(
        replay(&wf, json!({ "seed": 7 }), &bad_clock, &exec_orig),
        Err(WorkflowError::Divergence { step_index: 5, .. })
    ));
    let mut long_hist = outcome.history.clone();
    long_hist.events.push(outcome.history.events[0].clone());
    assert!(matches!(
        replay(&wf, json!({ "seed": 7 }), &long_hist, &exec_orig),
        Err(WorkflowError::Divergence { step_index: 5, .. })
    ));
    let mut wf_nocatch = pipeline_workflow();
    wf_nocatch.states.insert(
        "dispatch".into(),
        WorkflowStep::Task {
            task: "queue_send".into(),
            retry: RetryPolicy::default(),
            catch: None,
            next: Some("done".into()),
        },
    );
    let exec_fail = FakeTaskExecutor::default()
        .on_task("queue_send", vec![Err(TaskError::new("boom", "fail"))]);
    assert!(matches!(
        replay(&wf_nocatch, json!({ "seed": 7 }), &outcome.history, &exec_fail),
        Err(WorkflowError::Divergence { step_index: 3, ref actual, .. }) if actual.contains("boom")
    ));
}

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
