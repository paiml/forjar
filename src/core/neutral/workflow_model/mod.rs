//! FJ-SERVERLESS-001 W13: Neutral workflow graph model and structural validator.

#[cfg(test)]
mod tests_workflow_model;
mod validate;

pub use validate::validate_workflow_model;

use crate::core::error::ForjarError;
use crate::core::types::neutral_types::WorkflowSpec;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Maximum permitted retry attempts per step (spec §2.3 / N07).
pub const MAX_RETRY_ATTEMPTS: u32 = 10;

/// Supported provider-neutral workflow step kinds (spec §2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelStepKind {
    Task,
    Choice,
    Parallel,
    Wait,
    Pass,
    Callback,
}

impl ModelStepKind {
    /// Parse a snake_case step kind string into a supported variant.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "task" => Some(Self::Task),
            "choice" => Some(Self::Choice),
            "parallel" => Some(Self::Parallel),
            "wait" => Some(Self::Wait),
            "pass" => Some(Self::Pass),
            "callback" => Some(Self::Callback),
            _ => None,
        }
    }
}

/// One step in a neutral workflow graph (`deny_unknown_fields`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelStep {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catch: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub branches: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_max: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_s: Option<u32>,
}

impl ModelStep {
    /// All outgoing transition targets (`next`, `catch`, and `branches`).
    pub fn targets(&self) -> Vec<&str> {
        let mut out = Vec::with_capacity(2 + self.branches.len());
        out.extend(self.next.as_deref());
        out.extend(self.catch.as_deref());
        out.extend(self.branches.iter().map(String::as_str));
        out
    }
}

/// Provider-neutral workflow graph definition (`deny_unknown_fields`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowModel {
    pub name: String,
    pub wf_class: String,
    pub start: String,
    pub wf_timeout_s: u32,
    pub steps: BTreeMap<String, ModelStep>,
}

impl WorkflowModel {
    /// Convert a parsed [`WorkflowSpec`] into a typed [`WorkflowModel`].
    pub fn from_spec(spec: &WorkflowSpec, wf_timeout_s: u32) -> Result<Self, WorkflowModelError> {
        let mut steps = BTreeMap::new();
        for (name, raw) in &spec.wf_steps {
            let parsed: ModelStep = serde_yaml_ng::from_value(raw.clone())
                .map_err(|e| WorkflowModelError::InvalidStepSpec(name.clone(), e.to_string()))?;
            steps.insert(name.clone(), parsed);
        }
        Ok(Self {
            name: spec.wf_name.clone().unwrap_or_default(),
            wf_class: spec.wf_class.clone().unwrap_or_else(|| "short".into()),
            start: spec.wf_start_at.clone().unwrap_or_default(),
            wf_timeout_s,
            steps,
        })
    }
}

/// Typed validation errors for neutral workflow models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowModelError {
    MissingStartStep(String),
    UnsupportedStepKind { step: String, kind: String },
    UnknownTarget(String, String),
    UnreachableStep(String),
    CycleDetected(String),
    RetryBoundExceeded(String, u32),
    InvalidTimeout(String, u32),
    CallbackRequiresDurable(String, String),
    EmptyBranches(String, String),
    InvalidStepSpec(String, String),
}

impl fmt::Display for WorkflowModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingStartStep(s) => write!(f, "start step '{s}' not found"),
            Self::UnsupportedStepKind { step, kind } => {
                write!(f, "step '{step}' has unsupported kind '{kind}'")
            }
            Self::UnknownTarget(from, to) => write!(f, "step '{from}' has unknown target '{to}'"),
            Self::UnreachableStep(s) => write!(f, "step '{s}' is unreachable from start"),
            Self::CycleDetected(s) => write!(f, "cycle detected at step '{s}'"),
            Self::RetryBoundExceeded(s, r) => {
                write!(f, "step '{s}' retry_max {r} > {MAX_RETRY_ATTEMPTS}")
            }
            Self::InvalidTimeout(s, t) => write!(f, "invalid timeout {t}s for '{s}'"),
            Self::CallbackRequiresDurable(s, c) => {
                write!(f, "callback step '{s}' requires durable class (got '{c}')")
            }
            Self::EmptyBranches(s, k) => {
                write!(f, "{k} step '{s}' requires at least one branch")
            }
            Self::InvalidStepSpec(s, d) => write!(f, "invalid spec for step '{s}': {d}"),
        }
    }
}

impl std::error::Error for WorkflowModelError {}

impl From<WorkflowModelError> for ForjarError {
    fn from(err: WorkflowModelError) -> Self {
        ForjarError::validation(err.to_string())
    }
}
