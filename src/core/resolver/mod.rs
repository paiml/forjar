//! FJ-003: Template resolution and dependency DAG construction.
//!
//! Resolves `{{params.key}}` and `{{machine.name.field}}` templates.
//! Builds a DAG from explicit depends_on edges and computes topological order
//! using Kahn's algorithm with deterministic (alphabetical) tie-breaking.

mod dag;
mod data;
pub(crate) mod functions;
mod redaction;
mod resource;
mod secret_sources;
pub(crate) mod staleness;
pub(crate) mod template;

pub use dag::{build_execution_order, compute_parallel_waves, goal_closure, refuse_ring};
pub use data::{
    dependents_of_failures, resolve_data_sources, resolve_data_sources_isolated, DataSourceFailure,
};
pub use redaction::{carries_ciphertext, collect_secret_values, redact_transcript};
pub use resource::{
    has_unresolved_secret, resolve_all, resolve_or_fallback, resolve_or_fallback_tainted,
    resolve_resource_templates, resolve_resource_templates_with_secrets,
    unresolved_secret_resources, with_secret_placeholders, LINT_SECRET_PLACEHOLDER,
};
pub use secret_sources::{
    is_secret_bearing, resolve_for_display, secret_sources, text_secret_sources, SecretSources,
};
pub use template::resolve_template;
pub use template::{
    redact_secrets, resolve_secret_with_provider, resolve_template_tainted,
    resolve_template_with_secrets, take_resolution_taint, EXPORT_REDACTED_SECRET_PROVIDER,
};

#[cfg(test)]
pub(super) use crate::core::types::*;

#[cfg(test)]
mod tests_completeness;
#[cfg(test)]
mod tests_dag;
#[cfg(test)]
mod tests_data;
#[cfg(test)]
mod tests_functions;
#[cfg(test)]
mod tests_functions_b;
#[cfg(test)]
mod tests_goal_closure;
#[cfg(test)]
mod tests_helpers;
#[cfg(test)]
mod tests_proptest;
#[cfg(test)]
mod tests_proptest_templates;
#[cfg(test)]
mod tests_redaction;
#[cfg(test)]
mod tests_resource;
#[cfg(test)]
mod tests_resource_b;
#[cfg(test)]
mod tests_secret_sources;
#[cfg(test)]
mod tests_staleness;
#[cfg(test)]
mod tests_taint;
#[cfg(test)]
mod tests_template;
#[cfg(test)]
mod tests_template_b;
#[cfg(test)]
mod tests_waves;
