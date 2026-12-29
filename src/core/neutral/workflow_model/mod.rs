//! FJ-SERVERLESS-001 W13: Neutral workflow graph model and structural validator.

#[cfg(test)]
mod tests_workflow_model;
mod validate;

pub use validate::validate_workflow_model;

use crate::core::error::ForjarError;
use crate::core::types::neutral_types::WorkflowSpec;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorkflowModelError {
    #[error("start step '{0}' not found")]
    MissingStartStep(String),
    #[error("step '{step}' has unsupported kind '{kind}'")]
    UnsupportedStepKind { step: String, kind: String },
    #[error("step '{0}' has unknown target '{1}'")]
    UnknownTarget(String, String),
    #[error("step '{0}' is unreachable from start")]
    UnreachableStep(String),
    #[error("cycle detected at step '{0}'")]
    CycleDetected(String),
    #[error("step '{0}' retry_max {1} > {MAX_RETRY_ATTEMPTS}")]
    RetryBoundExceeded(String, u32),
    #[error("invalid timeout {1}s for '{0}'")]
    InvalidTimeout(String, u32),
    #[error("callback step '{0}' requires durable class (got '{1}')")]
    CallbackRequiresDurable(String, String),
    #[error("{1} step '{0}' requires at least one branch")]
    EmptyBranches(String, String),
    #[error("invalid spec for step '{0}': {1}")]
    InvalidStepSpec(String, String),
}

impl From<WorkflowModelError> for ForjarError {
    fn from(err: WorkflowModelError) -> Self {
        ForjarError::validation(err.to_string())
    }
}
