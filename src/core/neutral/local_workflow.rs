//! FJ-SERVERLESS-001 W18: deterministic local workflow runner, history, and replay.
//!
//! Pure-Rust interpreter for the neutral workflow step set (`pass`, `task`,
//! `choice`, `wait`, `succeed`, `fail`, with `retry` and `catch`). Uses a
//! logical clock (never sleeps) and BLAKE3 canonical hashes over step inputs
//! and outputs so recorded executions can be replayed with exact divergence
//! detection.

#[path = "local_workflow_types.rs"]
mod types;

pub use types::*;

use super::canonical_hash;
use serde_json::Value;
use std::collections::BTreeMap;

impl WorkflowDef {
    /// Deterministically validate state presence, targets, and retry bounds.
    pub fn validate(&self) -> Result<(), WorkflowError> {
        if self.name.trim().is_empty() {
            return Err(WorkflowError::InvalidDefinition(
                "empty workflow name".into(),
            ));
        }
        if self.max_steps == 0 {
            return Err(WorkflowError::InvalidDefinition(
                "max_steps must be >= 1".into(),
            ));
        }
        if self.states.is_empty() {
            return Err(WorkflowError::InvalidDefinition(
                "workflow has no states".into(),
            ));
        }
        if !self.states.contains_key(&self.start_at) {
            return Err(WorkflowError::UnknownState(self.start_at.clone()));
        }
        for (name, step) in &self.states {
            validate_step(name, step, &self.states)?;
        }
        Ok(())
    }
}

/// Execute `workflow` deterministically from `input`, recording [`ExecutionHistory`].
pub fn run(
    workflow: &WorkflowDef,
    input: Value,
    executor: &dyn TaskExecutor,
) -> Result<ExecutionOutcome, WorkflowError> {
    workflow.validate()?;
    let mut state_name = workflow.start_at.clone();
    let mut current = input;
    let mut clock_s: u64 = 0;
    let mut events = Vec::new();

    for step_index in 0..workflow.max_steps {
        let step = get_state(workflow, &state_name)?;
        let (event, next_val, next_state) = exec_step(
            step_index,
            &state_name,
            step,
            current,
            &mut clock_s,
            executor,
        )?;
        events.push(event);
        current = next_val;
        let Some(target) = next_state else {
            return Ok(ExecutionOutcome {
                output: current,
                history: ExecutionHistory {
                    workflow_name: workflow.name.clone(),
                    events,
                    logical_time_s: clock_s,
                },
            });
        };
        state_name = target;
    }

    Err(WorkflowError::StepLimitExceeded {
        max_steps: workflow.max_steps,
        state: state_name,
    })
}

/// Replay `workflow` against a recorded `history`, returning [`WorkflowError::Divergence`]
/// at the first `step_index` where state, kind, hashes, status, or clock diverge.
pub fn replay(
    workflow: &WorkflowDef,
    input: Value,
    history: &ExecutionHistory,
    executor: &dyn TaskExecutor,
) -> Result<ReplayReport, WorkflowError> {
    workflow.validate()?;
    if history.workflow_name != workflow.name {
        return Err(WorkflowError::Divergence {
            step_index: 0,
            expected: format!("workflow '{}'", history.workflow_name),
            actual: format!("workflow '{}'", workflow.name),
        });
    }
    let mut state_name = workflow.start_at.clone();
    let mut current = input;
    let mut clock_s: u64 = 0;

    for step_index in 0..workflow.max_steps {
        let step = get_state(workflow, &state_name)?;
        let expected = history
            .events
            .get(step_index)
            .ok_or_else(|| WorkflowError::Divergence {
                step_index,
                expected: "end of history".into(),
                actual: format!("state '{state_name}' ({})", step.kind()),
            })?;
        let (actual, next_val, next_state) = match exec_step(
            step_index,
            &state_name,
            step,
            current,
            &mut clock_s,
            executor,
        ) {
            Ok(v) => v,
            Err(
                err @ (WorkflowError::TaskFailed { .. } | WorkflowError::WorkflowFailed { .. }),
            ) => {
                return Err(WorkflowError::Divergence {
                    step_index,
                    expected: format!("state '{}' ({:?})", expected.state, expected.status),
                    actual: err.to_string(),
                });
            }
            Err(err) => return Err(err),
        };
        compare_event(step_index, expected, &actual)?;
        current = next_val;
        let Some(target) = next_state else {
            return finish_replay(step_index + 1, history, current, clock_s);
        };
        state_name = target;
    }

    Err(WorkflowError::StepLimitExceeded {
        max_steps: workflow.max_steps,
        state: state_name,
    })
}

fn finish_replay(
    verified: usize,
    history: &ExecutionHistory,
    final_output: Value,
    logical_time_s: u64,
) -> Result<ReplayReport, WorkflowError> {
    if let Some(extra) = history.events.get(verified) {
        return Err(WorkflowError::Divergence {
            step_index: verified,
            expected: format!("state '{}' ({})", extra.state, extra.kind),
            actual: "workflow terminated early".into(),
        });
    }
    if history.logical_time_s != logical_time_s {
        return Err(WorkflowError::Divergence {
            step_index: verified,
            expected: format!("logical_time_s {}", history.logical_time_s),
            actual: format!("logical_time_s {logical_time_s}"),
        });
    }
    Ok(ReplayReport {
        steps_verified: verified,
        final_output,
        logical_time_s,
    })
}

fn get_state<'a>(workflow: &'a WorkflowDef, name: &str) -> Result<&'a WorkflowStep, WorkflowError> {
    workflow
        .states
        .get(name)
        .ok_or_else(|| WorkflowError::UnknownState(name.into()))
}

fn require_target(
    states: &BTreeMap<String, WorkflowStep>,
    target: &str,
) -> Result<(), WorkflowError> {
    if states.contains_key(target) {
        Ok(())
    } else {
        Err(WorkflowError::UnknownState(target.into()))
    }
}

fn require_opt_target(
    states: &BTreeMap<String, WorkflowStep>,
    target: Option<&str>,
) -> Result<(), WorkflowError> {
    if let Some(t) = target {
        require_target(states, t)?;
    }
    Ok(())
}

fn validate_step(
    name: &str,
    step: &WorkflowStep,
    states: &BTreeMap<String, WorkflowStep>,
) -> Result<(), WorkflowError> {
    match step {
        WorkflowStep::Pass { next, .. } | WorkflowStep::Wait { next, .. } => {
            require_opt_target(states, next.as_deref())
        }
        WorkflowStep::Task {
            task,
            retry,
            catch,
            next,
        } => validate_task_step(name, task, retry, catch.as_deref(), next.as_deref(), states),
        WorkflowStep::Choice { branches, default } => {
            for br in branches {
                if br.field.trim().is_empty() {
                    return Err(WorkflowError::InvalidDefinition(format!(
                        "choice state '{name}' has empty branch field"
                    )));
                }
                require_target(states, &br.next)?;
            }
            require_target(states, default)
        }
        WorkflowStep::Succeed | WorkflowStep::Fail { .. } => Ok(()),
    }
}

fn validate_task_step(
    name: &str,
    task: &str,
    retry: &RetryPolicy,
    catch: Option<&str>,
    next: Option<&str>,
    states: &BTreeMap<String, WorkflowStep>,
) -> Result<(), WorkflowError> {
    if task.trim().is_empty() {
        return Err(WorkflowError::InvalidDefinition(format!(
            "state '{name}' has empty task name"
        )));
    }
    if retry.max_attempts == 0 {
        return Err(WorkflowError::InvalidDefinition(format!(
            "state '{name}' retry.max_attempts must be >= 1"
        )));
    }
    require_opt_target(states, catch)?;
    require_opt_target(states, next)
}

fn hash_value(v: &Value) -> Result<String, WorkflowError> {
    canonical_hash(v).map_err(|e| WorkflowError::HashError(e.to_string()))
}

fn lookup_field<'a>(input: &'a Value, path: &str) -> Option<&'a Value> {
    let trimmed = path.strip_prefix("$.").unwrap_or(path);
    trimmed.split('.').try_fold(input, |cur, seg| cur.get(seg))
}

fn matches_predicate(val: Option<&Value>, pred: &ChoicePredicate) -> bool {
    match pred {
        ChoicePredicate::Equals { value } => val == Some(value),
        ChoicePredicate::In { values } => val.is_some_and(|v| values.contains(v)),
        ChoicePredicate::Present => val.is_some(),
    }
}

fn eval_choice(branches: &[ChoiceBranch], default: &str, input: &Value) -> String {
    branches
        .iter()
        .find(|br| matches_predicate(lookup_field(input, &br.field), &br.predicate))
        .map_or_else(|| default.to_string(), |br| br.next.clone())
}

type StepOut = (Value, u32, EventStatus, Option<String>);

struct TaskCall<'a> {
    state: &'a str,
    task: &'a str,
    retry: &'a RetryPolicy,
    catch: Option<&'a str>,
    next: Option<&'a str>,
}

fn exec_task(
    call: &TaskCall<'_>,
    input: &Value,
    clock_s: &mut u64,
    executor: &dyn TaskExecutor,
) -> Result<StepOut, WorkflowError> {
    let mut last_err = TaskError::new("unknown", "no attempts executed");
    for attempt in 1..=call.retry.max_attempts {
        match executor.execute(call.task, input, attempt) {
            Ok(out) => {
                return Ok((
                    out,
                    attempt,
                    EventStatus::Completed,
                    call.next.map(str::to_string),
                ));
            }
            Err(err) => {
                last_err = err;
                if attempt < call.retry.max_attempts {
                    *clock_s = clock_s.saturating_add(call.retry.interval_s);
                }
            }
        }
    }
    if let Some(target) = call.catch {
        let caught = serde_json::json!({
            "error": last_err.code,
            "cause": last_err.message,
            "state": call.state,
            "task": call.task,
            "attempts": call.retry.max_attempts,
        });
        return Ok((
            caught,
            call.retry.max_attempts,
            EventStatus::Caught,
            Some(target.into()),
        ));
    }
    Err(WorkflowError::TaskFailed {
        state: call.state.into(),
        task: call.task.into(),
        attempts: call.retry.max_attempts,
        detail: last_err.to_string(),
    })
}

fn exec_step(
    step_index: usize,
    state: &str,
    step: &WorkflowStep,
    input: Value,
    clock_s: &mut u64,
    executor: &dyn TaskExecutor,
) -> Result<(HistoryEvent, Value, Option<String>), WorkflowError> {
    let input_hash = hash_value(&input)?;
    let kind = step.kind();
    let (output, attempts, status, next_state) = match step {
        WorkflowStep::Pass { result, next } => (
            result.clone().unwrap_or(input),
            1,
            EventStatus::Completed,
            next.clone(),
        ),
        WorkflowStep::Choice { branches, default } => {
            let target = eval_choice(branches, default, &input);
            (input, 1, EventStatus::Completed, Some(target))
        }
        WorkflowStep::Wait { seconds, next } => {
            *clock_s = clock_s.saturating_add(*seconds);
            (input, 1, EventStatus::Completed, next.clone())
        }
        WorkflowStep::Task {
            task,
            retry,
            catch,
            next,
        } => {
            let call = TaskCall {
                state,
                task,
                retry,
                catch: catch.as_deref(),
                next: next.as_deref(),
            };
            exec_task(&call, &input, clock_s, executor)?
        }
        WorkflowStep::Succeed => (input, 1, EventStatus::Completed, None),
        WorkflowStep::Fail { error, cause } => {
            return Err(WorkflowError::WorkflowFailed {
                state: state.into(),
                error: error.clone(),
                cause: cause.clone(),
            });
        }
    };
    let output_hash = hash_value(&output)?;
    let event = HistoryEvent {
        step_index,
        state: state.into(),
        kind,
        logical_time_s: *clock_s,
        input_hash,
        output_hash,
        attempts,
        status,
    };
    Ok((event, output, next_state))
}

fn compare_event(
    step_index: usize,
    expected: &HistoryEvent,
    actual: &HistoryEvent,
) -> Result<(), WorkflowError> {
    let checks = [
        (
            expected.step_index == actual.step_index,
            format!("step_index {}", expected.step_index),
            format!("step_index {}", actual.step_index),
        ),
        (
            expected.state == actual.state,
            format!("state '{}'", expected.state),
            format!("state '{}'", actual.state),
        ),
        (
            expected.kind == actual.kind,
            format!("kind {}", expected.kind),
            format!("kind {}", actual.kind),
        ),
        (
            expected.input_hash == actual.input_hash,
            format!("input_hash {}", expected.input_hash),
            format!("input_hash {}", actual.input_hash),
        ),
        (
            expected.output_hash == actual.output_hash,
            format!("output_hash {}", expected.output_hash),
            format!("output_hash {}", actual.output_hash),
        ),
        (
            expected.attempts == actual.attempts,
            format!("attempts {}", expected.attempts),
            format!("attempts {}", actual.attempts),
        ),
        (
            expected.status == actual.status,
            format!("status {:?}", expected.status),
            format!("status {:?}", actual.status),
        ),
        (
            expected.logical_time_s == actual.logical_time_s,
            format!("logical_time_s {}", expected.logical_time_s),
            format!("logical_time_s {}", actual.logical_time_s),
        ),
    ];
    for (ok, exp, act) in checks {
        if !ok {
            return Err(WorkflowError::Divergence {
                step_index,
                expected: exp,
                actual: act,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "local_workflow_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "local_workflow_strict_tests.rs"]
mod strict_tests;

#[cfg(test)]
#[path = "local_workflow_choice_tests.rs"]
mod choice_tests;
