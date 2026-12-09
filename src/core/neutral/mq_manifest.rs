//! FJ-SERVERLESS-001 M01 / §2.1: multi-resource merge-queue manifest loader and cross-resource
//! wiring validator linking `merge_queue` to its `queue`, `service_identity`, and durable
//! `workflow` resources and running all N18–N23 shape checks.

use super::mq_spec::{
    validate_merge_queue_shapes, MergeQueueSpec, MqShapeViolation, MqWiringContext,
    DEFAULT_HOTFIX_ACTORS,
};
use crate::core::types::neutral_types::{QueueSpec, ServiceIdentitySpec, WorkflowSpec};
use serde_yaml_ng::{Mapping, Value};
use std::collections::BTreeMap;
use std::fmt;

/// Typed errors produced when parsing or cross-wiring a merge-queue neutral manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MqManifestError {
    YamlParse(String),
    MissingResources,
    NoMergeQueueDeclared,
    InvalidResourceSpec {
        resource: String,
        kind: String,
        detail: String,
    },
    DanglingWorkflowRef {
        merge_queue: String,
        workflow: String,
    },
    NonDurableWorkflow {
        merge_queue: String,
        workflow: String,
        actual_class: Option<String>,
    },
    ShapeViolations {
        merge_queue: String,
        violations: Vec<MqShapeViolation>,
    },
}

impl fmt::Display for MqManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::YamlParse(e) => write!(f, "manifest YAML parse error: {e}"),
            Self::MissingResources => f.write_str("manifest missing top-level `resources` mapping"),
            Self::NoMergeQueueDeclared => {
                f.write_str("manifest declares no `type: merge_queue` resource")
            }
            Self::InvalidResourceSpec {
                resource,
                kind,
                detail,
            } => write!(f, "resource '{resource}' ({kind}): {detail}"),
            Self::DanglingWorkflowRef {
                merge_queue,
                workflow,
            } => write!(
                f,
                "merge_queue '{merge_queue}' references missing workflow '{workflow}'"
            ),
            Self::NonDurableWorkflow {
                merge_queue,
                workflow,
                actual_class,
            } => write!(
                f,
                "merge_queue '{merge_queue}' workflow '{workflow}' must have wf_class 'durable', got {actual_class:?}"
            ),
            Self::ShapeViolations {
                merge_queue,
                violations,
            } => {
                let list: Vec<String> = violations.iter().map(ToString::to_string).collect();
                write!(
                    f,
                    "merge_queue '{merge_queue}' failed {} shape check(s): {}",
                    violations.len(),
                    list.join("; ")
                )
            }
        }
    }
}

impl std::error::Error for MqManifestError {}

/// Validated neutral manifest containing one or more cross-wired `merge_queue` resources.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedMqManifest {
    pub merge_queues: BTreeMap<String, MergeQueueSpec>,
    pub queues: BTreeMap<String, QueueSpec>,
    pub identities: BTreeMap<String, ServiceIdentitySpec>,
    pub workflows: BTreeMap<String, WorkflowSpec>,
}

fn extract_prefixed(map: &Mapping, prefix: &str) -> Mapping {
    let mut out = Mapping::new();
    for (k, v) in map {
        if k.as_str().is_some_and(|s| s.starts_with(prefix)) {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

fn decode_section<T: serde::de::DeserializeOwned>(
    resource: &str,
    kind: &str,
    map: &Mapping,
    prefix: &str,
) -> Result<T, MqManifestError> {
    let keys = extract_prefixed(map, prefix);
    serde_yaml_ng::from_value(Value::Mapping(keys)).map_err(|e| {
        MqManifestError::InvalidResourceSpec {
            resource: resource.to_owned(),
            kind: kind.to_owned(),
            detail: e.to_string(),
        }
    })
}

/// Parse a neutral multi-resource YAML document, resolve cross-resource references
/// (`mq_identity -> service_identity`, `mq_events -> queue`, `mq_workflow -> durable workflow`),
/// and enforce all N18–N23 shapes with `allowed_hotfix_actors` (use [`DEFAULT_HOTFIX_ACTORS`]
/// for the §3.3 default).
pub fn parse_and_validate_mq_manifest(
    yaml: &str,
    allowed_hotfix_actors: &[&str],
) -> Result<ValidatedMqManifest, MqManifestError> {
    let root: Value =
        serde_yaml_ng::from_str(yaml).map_err(|e| MqManifestError::YamlParse(e.to_string()))?;
    let resources = root
        .get("resources")
        .and_then(Value::as_mapping)
        .ok_or(MqManifestError::MissingResources)?;

    let mut manifest = ValidatedMqManifest {
        merge_queues: BTreeMap::new(),
        queues: BTreeMap::new(),
        identities: BTreeMap::new(),
        workflows: BTreeMap::new(),
    };
    for (id_val, body) in resources {
        let Some(id) = id_val.as_str() else { continue };
        let Some(map) = body.as_mapping() else {
            continue;
        };
        let kind = map.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "merge_queue" => {
                manifest
                    .merge_queues
                    .insert(id.to_owned(), decode_section(id, kind, map, "mq_")?);
            }
            "queue" => {
                manifest
                    .queues
                    .insert(id.to_owned(), decode_section(id, kind, map, "queue_")?);
            }
            "service_identity" => {
                manifest
                    .identities
                    .insert(id.to_owned(), decode_section(id, kind, map, "identity_")?);
            }
            "workflow" => {
                manifest
                    .workflows
                    .insert(id.to_owned(), decode_section(id, kind, map, "wf_")?);
            }
            _ => {}
        }
    }
    if manifest.merge_queues.is_empty() {
        return Err(MqManifestError::NoMergeQueueDeclared);
    }
    validate_cross_wiring(&manifest, allowed_hotfix_actors)?;
    Ok(manifest)
}

fn validate_cross_wiring(
    manifest: &ValidatedMqManifest,
    allowed_hotfix_actors: &[&str],
) -> Result<(), MqManifestError> {
    for (mq_id, spec) in &manifest.merge_queues {
        let identity_for = spec
            .mq_identity
            .as_deref()
            .and_then(|r| manifest.identities.get(r))
            .and_then(|id| id.identity_for.as_deref());
        let events_queue_ordered = spec
            .mq_events
            .as_deref()
            .and_then(|r| manifest.queues.get(r))
            .and_then(|q| q.queue_ordered);
        let ctx = MqWiringContext {
            identity_for,
            events_queue_ordered,
            allowed_hotfix_actors,
        };
        let violations = validate_merge_queue_shapes(spec, &ctx);
        if !violations.is_empty() {
            return Err(MqManifestError::ShapeViolations {
                merge_queue: mq_id.clone(),
                violations,
            });
        }
        check_workflow_wiring(mq_id, spec, &manifest.workflows)?;
    }
    Ok(())
}

fn check_workflow_wiring(
    mq_id: &str,
    spec: &MergeQueueSpec,
    workflows: &BTreeMap<String, WorkflowSpec>,
) -> Result<(), MqManifestError> {
    let wf_name = spec.mq_workflow.as_deref().unwrap_or("").trim();
    let Some(wf) = workflows.get(wf_name) else {
        return Err(MqManifestError::DanglingWorkflowRef {
            merge_queue: mq_id.to_owned(),
            workflow: wf_name.to_owned(),
        });
    };
    if wf.wf_class.as_deref() != Some("durable") {
        return Err(MqManifestError::NonDurableWorkflow {
            merge_queue: mq_id.to_owned(),
            workflow: wf_name.to_owned(),
            actual_class: wf.wf_class.clone(),
        });
    }
    Ok(())
}

/// Convenience wrapper using [`DEFAULT_HOTFIX_ACTORS`] from FJ-SERVERLESS-001 §3.3 N22.
pub fn parse_and_validate_default_mq_manifest(
    yaml: &str,
) -> Result<ValidatedMqManifest, MqManifestError> {
    parse_and_validate_mq_manifest(yaml, DEFAULT_HOTFIX_ACTORS)
}

#[cfg(test)]
#[path = "mq_manifest_tests.rs"]
mod tests;
