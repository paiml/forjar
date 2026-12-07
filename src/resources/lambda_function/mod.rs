//! W08b/W08c (#1659, #1660): `lambda_function` build, static ELF check, deterministic zip,
//! sha256 drift check, and publish + alias-last apply.

mod apply;
pub mod artifact;
#[cfg(test)]
mod gate_tests;
mod script;
#[cfg(test)]
mod tests;
#[cfg(all(test, unix))]
mod tests_apply;
#[cfg(all(test, unix))]
mod tests_apply_harness;
#[cfg(all(test, unix))]
mod tests_check;
#[cfg(all(test, unix))]
mod tests_state;

use std::collections::BTreeMap;

use crate::core::error::ForjarError;
use crate::core::types::{
    validate_lambda_spec, Resource, DEFAULT_ALIAS, DEFAULT_MEMORY, DEFAULT_TIMEOUT,
};

pub use apply::apply_script;
pub use script::{check_script, state_query_script};

/// Fixed AWS Lambda runtime enforced by spec A02.
pub const RUNTIME: &str = "provided.al2023";
/// Fixed AWS Lambda handler enforced by spec A02.
pub const HANDLER: &str = "bootstrap";
/// Fixed AWS X-Ray tracing mode enforced by spec A02.
pub const TRACING: &str = "Active";

/// A validated, resolved `lambda_function` declaration with defaults applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LambdaFunction {
    pub function: String,
    pub region: String,
    pub arch: String,
    pub crate_path: String,
    pub bin: String,
    pub role: String,
    pub memory: u32,
    pub timeout: u32,
    pub alias: String,
    pub env: BTreeMap<String, String>,
    pub absent: bool,
}

fn require_field(value: &Option<String>, name: &str) -> Result<String, ForjarError> {
    value
        .clone()
        .ok_or_else(|| ForjarError::validation(format!("{name} is required")))
}

/// Re-validate a resolved `lambda_function` declaration before any value reaches shell.
///
/// Parse-time validation replaces `{{ .. }}` spans with stand-ins; running `validate_lambda_spec`
/// here ensures resolved template values cannot smuggle `../`, flags, bad ARNs, or shell
/// metacharacters into generated scripts.
///
/// # Errors
///
/// Returns `ForjarError::Validation` when any required field is absent or invalid, or when
/// `state` is anything other than `present`, `absent`, or unset.
pub fn spec_of(resource: &Resource) -> Result<LambdaFunction, ForjarError> {
    validate_lambda_spec(&resource.lambda)?;
    match resource.state.as_deref() {
        None | Some("present" | "absent") => {}
        Some(other) => {
            return Err(ForjarError::validation(format!(
                "lambda_function: state '{other}' is not supported (must be present or absent)"
            )));
        }
    }
    let l = &resource.lambda;
    Ok(LambdaFunction {
        function: require_field(&l.lambda_function, "lambda_function")?,
        region: require_field(&l.lambda_region, "lambda_region")?,
        arch: require_field(&l.lambda_arch, "lambda_arch")?,
        crate_path: require_field(&l.lambda_crate, "lambda_crate")?,
        bin: require_field(&l.lambda_bin, "lambda_bin")?,
        role: require_field(&l.lambda_role, "lambda_role")?,
        memory: l.lambda_memory.unwrap_or(DEFAULT_MEMORY),
        timeout: l.lambda_timeout.unwrap_or(DEFAULT_TIMEOUT),
        alias: l
            .lambda_alias
            .clone()
            .unwrap_or_else(|| DEFAULT_ALIAS.to_string()),
        env: l.lambda_env.clone(),
        absent: resource.state.as_deref() == Some("absent"),
    })
}
