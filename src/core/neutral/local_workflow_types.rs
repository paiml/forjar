//! Types and typed error taxonomy for the FJ-SERVERLESS-001 W18 local workflow runner.

use crate::core::error::ForjarError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt;

/// Default upper bound on executed steps before cycle protection triggers.
pub const DEFAULT_MAX_STEPS: usize = 256;

/// Typed error returned by a [`TaskExecutor`] on a single attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskError {
    pub code: String,
    pub message: String,
}

impl TaskError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for TaskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for TaskError {}

/// Typed failure taxonomy for local workflow validation, execution, and replay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowError {
    InvalidDefinition(String),
    UnknownState(String),
    StepLimitExceeded {
        max_steps: usize,
        state: String,
    },
    TaskFailed {
        state: String,
        task: String,
        attempts: u32,
        detail: String,
    },
    WorkflowFailed {
        state: String,
        error: String,
        cause: String,
    },
    HashError(String),
    Divergence {
        step_index: usize,
        expected: String,
        actual: String,
    },
}

impl fmt::Display for WorkflowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDefinition(msg) => write!(f, "invalid workflow definition: {msg}"),
            Self::UnknownState(state) => write!(f, "unknown workflow state '{state}'"),
            Self::StepLimitExceeded { max_steps, state } => {
                write!(f, "workflow exceeded max_steps ({max_steps}) at '{state}'")
            }
            Self::TaskFailed {
                state,
                task,
                attempts,
                detail,
            } => write!(
                f,
                "task '{task}' in state '{state}' failed after {attempts} attempt(s): {detail}"
            ),
            Self::WorkflowFailed {
                state,
                error,
                cause,
            } => write!(f, "workflow failed at state '{state}': {error} ({cause})"),
            Self::HashError(msg) => write!(f, "canonical hash failed: {msg}"),
            Self::Divergence {
                step_index,
                expected,
                actual,
            } => write!(
                f,
                "replay divergence at step {step_index}: expected {expected}, got {actual}"
            ),
        }
    }
}

impl std::error::Error for WorkflowError {}

impl From<WorkflowError> for ForjarError {
    fn from(err: WorkflowError) -> Self {
        match &err {
            WorkflowError::InvalidDefinition(_) | WorkflowError::UnknownState(_) => {
                ForjarError::validation(err.to_string())
            }
            _ => ForjarError::other(err.to_string()),
        }
    }
}

/// Deterministic retry policy for a `Task` state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub interval_s: u64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 1,
            interval_s: 0,
        }
    }
}

/// Deterministic predicate evaluated against a JSON field in a `Choice` state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ChoicePredicate {
    Equals { value: Value },
    In { values: Vec<Value> },
    Present,
}

/// One branch of a `Choice` state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChoiceBranch {
    pub field: String,
    pub predicate: ChoicePredicate,
    pub next: String,
}

/// Neutral workflow state variants supported by the local runner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkflowStep {
    Pass {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<String>,
    },
    Task {
        task: String,
        #[serde(default)]
        retry: RetryPolicy,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        catch: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<String>,
    },
    Choice {
        branches: Vec<ChoiceBranch>,
        default: String,
    },
    Wait {
        seconds: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<String>,
    },
    Succeed,
    Fail {
        error: String,
        cause: String,
    },
}

/// Discriminant recorded in [`HistoryEvent`] for each executed step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Pass,
    Task,
    Choice,
    Wait,
    Succeed,
    Fail,
}

impl fmt::Display for StepKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl WorkflowStep {
    pub fn kind(&self) -> StepKind {
        match self {
            Self::Pass { .. } => StepKind::Pass,
            Self::Task { .. } => StepKind::Task,
            Self::Choice { .. } => StepKind::Choice,
            Self::Wait { .. } => StepKind::Wait,
            Self::Succeed => StepKind::Succeed,
            Self::Fail { .. } => StepKind::Fail,
        }
    }
}

/// Outcome status of a single recorded [`HistoryEvent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventStatus {
    Completed,
    Caught,
    Failed,
}

/// Named workflow definition with a start state and bounded step limit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowDef {
    pub name: String,
    pub start_at: String,
    pub states: BTreeMap<String, WorkflowStep>,
    pub max_steps: usize,
}

impl WorkflowDef {
    pub fn new(
        name: impl Into<String>,
        start_at: impl Into<String>,
        states: BTreeMap<String, WorkflowStep>,
    ) -> Self {
        Self {
            name: name.into(),
            start_at: start_at.into(),
            states,
            max_steps: DEFAULT_MAX_STEPS,
        }
    }
}

/// One deterministic event in a workflow's [`ExecutionHistory`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryEvent {
    pub step_index: usize,
    pub state: String,
    pub kind: StepKind,
    pub logical_time_s: u64,
    pub input_hash: String,
    pub output_hash: String,
    pub attempts: u32,
    pub status: EventStatus,
}

/// Ordered execution history produced by [`super::run`] and verified by [`super::replay`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionHistory {
    pub workflow_name: String,
    pub events: Vec<HistoryEvent>,
    pub logical_time_s: u64,
}

/// Result of a successful workflow execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionOutcome {
    pub output: Value,
    pub history: ExecutionHistory,
}

/// Summary returned when [`super::replay`] verifies every event without divergence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplayReport {
    pub steps_verified: usize,
    pub final_output: Value,
    pub logical_time_s: u64,
}

/// Task execution seam implemented by local adapters and deterministic fakes.
pub trait TaskExecutor {
    fn execute(&self, task: &str, input: &Value, attempt: u32) -> Result<Value, TaskError>;
}
