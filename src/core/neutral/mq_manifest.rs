//! FJ-SERVERLESS-001 M01 / §2.1: multi-resource merge-queue manifest loader and cross-resource
//! wiring validator linking `merge_queue` to its `queue`, `service_identity`, and durable
//! `workflow` resources and running all N18–N23 shape checks.

use super::mq_spec::{
    validate_merge_queue_shapes, MergeQueueSpec, MqShapeViolation, MqWiringContext,
    DEFAULT_HOTFIX_ACTORS,
};
use crate::core::types::neutral_types::{
    FunctionSpec, LogSinkSpec, QueueSpec, ServiceIdentitySpec, WorkflowSpec,
};
use serde_yaml_ng::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Generic resource envelope keys permitted alongside type-specific keys.
const ENVELOPE_KEYS: &[&str] = &["type", "provider", "machine", "depends_on"];

/// Typed errors produced when parsing or cross-wiring a merge-queue neutral manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MqManifestError {
    YamlParse(String),
    MissingResources,
    NoMergeQueueDeclared,
    InvalidResourceEntry {
        detail: String,
    },
    UnknownResourceType {
        resource: String,
        kind: String,
    },
    InvalidResourceSpec {
        resource: String,
        kind: String,
        detail: String,
    },
    MissingWorkflowRef {
        merge_queue: String,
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
    DanglingDependsOn {
        resource: String,
        target: String,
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
            Self::InvalidResourceEntry { detail } => {
                write!(f, "invalid resource entry in manifest: {detail}")
            }
            Self::UnknownResourceType { resource, kind } => {
                write!(f, "resource '{resource}' has unknown resource type '{kind}'")
            }
            Self::InvalidResourceSpec {
                resource,
                kind,
                detail,
            } => write!(f, "resource '{resource}' ({kind}): {detail}"),
            Self::MissingWorkflowRef { merge_queue } => {
                write!(f, "merge_queue '{merge_queue}' missing required `mq_workflow`")
            }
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
            Self::DanglingDependsOn { resource, target } => write!(
                f,
                "resource '{resource}' depends_on missing resource '{target}'"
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
    pub functions: BTreeMap<String, FunctionSpec>,
    pub log_sinks: BTreeMap<String, LogSinkSpec>,
}

/// Strip only the allow-listed generic envelope keys so every remaining key (including
/// misspelled, unprefixed, or cross-type keys) reaches the spec struct's `deny_unknown_fields`.
fn extract_spec_keys(map: &Mapping) -> Mapping {
    let mut out = Mapping::new();
    for (k, v) in map {
        if !k.as_str().is_some_and(|s| ENVELOPE_KEYS.contains(&s)) {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

fn decode_section<T: serde::de::DeserializeOwned>(
    resource: &str,
    kind: &str,
    map: &Mapping,
) -> Result<T, MqManifestError> {
    let keys = extract_spec_keys(map);
    serde_yaml_ng::from_value(Value::Mapping(keys)).map_err(|e| {
        MqManifestError::InvalidResourceSpec {
            resource: resource.to_owned(),
            kind: kind.to_owned(),
            detail: e.to_string(),
        }
    })
}

fn insert_resource(
    manifest: &mut ValidatedMqManifest,
    id: &str,
    map: &Mapping,
) -> Result<(), MqManifestError> {
    let Some(kind) = map.get("type").and_then(Value::as_str) else {
        return Err(MqManifestError::InvalidResourceEntry {
            detail: format!("resource '{id}' missing string `type`"),
        });
    };
    match kind {
        "merge_queue" => {
            manifest
                .merge_queues
                .insert(id.to_owned(), decode_section(id, kind, map)?);
        }
        "queue" => {
            manifest
                .queues
                .insert(id.to_owned(), decode_section(id, kind, map)?);
        }
        "service_identity" => {
            manifest
                .identities
                .insert(id.to_owned(), decode_section(id, kind, map)?);
        }
        "workflow" => {
            manifest
                .workflows
                .insert(id.to_owned(), decode_section(id, kind, map)?);
        }
        "function" => {
            manifest
                .functions
                .insert(id.to_owned(), decode_section(id, kind, map)?);
        }
        "log_sink" => {
            manifest
                .log_sinks
                .insert(id.to_owned(), decode_section(id, kind, map)?);
        }
        other => {
            return Err(MqManifestError::UnknownResourceType {
                resource: id.to_owned(),
                kind: other.to_owned(),
            });
        }
    }
    Ok(())
}

fn parse_depends_on(id: &str, map: &Mapping) -> Result<Vec<String>, MqManifestError> {
    let Some(val) = map.get("depends_on") else {
        return Ok(Vec::new());
    };
    let Some(seq) = val.as_sequence() else {
        return Err(MqManifestError::InvalidResourceEntry {
            detail: format!("resource '{id}' `depends_on` must be a sequence of resource IDs"),
        });
    };
    let mut deps = Vec::with_capacity(seq.len());
    let mut seen = BTreeSet::new();
    for item in seq {
        let Some(target) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            return Err(MqManifestError::InvalidResourceEntry {
                detail: format!("resource '{id}' `depends_on` contains blank or non-string entry"),
            });
        };
        if target == id {
            return Err(MqManifestError::InvalidResourceEntry {
                detail: format!("resource '{id}' `depends_on` cannot reference itself"),
            });
        }
        if !seen.insert(target) {
            return Err(MqManifestError::InvalidResourceEntry {
                detail: format!(
                    "resource '{id}' `depends_on` contains duplicate target '{target}'"
                ),
            });
        }
        deps.push(target.to_owned());
    }
    Ok(deps)
}

/// Parse a neutral multi-resource YAML document, decode every supported neutral resource under
/// `deny_unknown_fields`, resolve cross-resource references (`depends_on`, `mq_identity ->
/// service_identity`, `mq_events -> queue`, `mq_workflow -> durable workflow`), and enforce all
/// N18–N23 shapes with `allowed_hotfix_actors` (use [`DEFAULT_HOTFIX_ACTORS`] for the §3.3
/// default).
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
        functions: BTreeMap::new(),
        log_sinks: BTreeMap::new(),
    };
    let mut declared = BTreeSet::new();
    let mut deps_by_resource = Vec::new();
    for (id_val, body) in resources {
        let Some(id) = id_val.as_str() else {
            return Err(MqManifestError::InvalidResourceEntry {
                detail: format!("non-string resource key {id_val:?}"),
            });
        };
        if id.trim().is_empty() || id.trim() != id {
            return Err(MqManifestError::InvalidResourceEntry {
                detail: format!(
                    "resource key '{id}' must be non-empty without leading or trailing whitespace"
                ),
            });
        }
        let Some(map) = body.as_mapping() else {
            return Err(MqManifestError::InvalidResourceEntry {
                detail: format!("resource '{id}' body must be a mapping"),
            });
        };
        declared.insert(id.to_owned());
        deps_by_resource.push((id.to_owned(), parse_depends_on(id, map)?));
        insert_resource(&mut manifest, id, map)?;
    }
    for (resource, deps) in deps_by_resource {
        for target in deps {
            if !declared.contains(&target) {
                return Err(MqManifestError::DanglingDependsOn { resource, target });
            }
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
            .map(str::trim)
            .and_then(|r| manifest.identities.get(r))
            .and_then(|id| id.identity_for.as_deref());
        let events_queue_ordered = spec
            .mq_events
            .as_deref()
            .map(str::trim)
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
    let wf_name = spec.mq_workflow.as_deref().map(str::trim).unwrap_or("");
    if wf_name.is_empty() {
        return Err(MqManifestError::MissingWorkflowRef {
            merge_queue: mq_id.to_owned(),
        });
    }
    let Some(wf) = workflows.get(wf_name) else {
        return Err(MqManifestError::DanglingWorkflowRef {
            merge_queue: mq_id.to_owned(),
            workflow: wf_name.to_owned(),
        });
    };
    if wf.wf_class.as_deref().map(str::trim) != Some("durable") {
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
