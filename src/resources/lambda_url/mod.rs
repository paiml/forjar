//! W08d (Refs #1621, Refs #1636): `lambda_url` — one AWS Lambda Function URL as declared state.
//!
//! Enforces spec N01: `url_auth: NONE` (case-insensitive) is refused unless `url_verify` is
//! explicitly set to an approved request verifier (`github_hmac_sha256`). `url_auth: AWS_IAM`
//! (the default) is allowed without `url_verify`.

#[cfg(test)]
mod gate_tests;
mod script;
#[cfg(test)]
mod tests;
#[cfg(all(test, unix))]
mod tests_apply;
#[cfg(all(test, unix))]
mod tests_check;

use crate::core::error::ForjarError;
use crate::core::types::{validate_lambda_url_spec, Resource, UrlAuth, DEFAULT_URL_AUTH};

pub use script::{apply_script, check_script, state_query_script};

/// Statement ID used when granting public `lambda:InvokeFunctionUrl` permission for `NONE` auth.
pub const PUBLIC_URL_STATEMENT_ID: &str = "forjar-lambda-url-public";

/// A validated, resolved `lambda_url` declaration with defaults applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LambdaUrl {
    pub function: String,
    pub region: String,
    pub auth: UrlAuth,
    pub verify: Option<String>,
    pub qualifier: Option<String>,
    pub absent: bool,
}

fn require_field(value: &Option<String>, name: &str) -> Result<String, ForjarError> {
    value
        .clone()
        .ok_or_else(|| ForjarError::validation(format!("{name} is required")))
}

/// Re-validate a resolved `lambda_url` declaration before any value reaches shell.
///
/// Parse-time validation replaces `{{ .. }}` spans with stand-ins; running
/// `validate_lambda_url_spec` here ensures resolved template values cannot bypass N01 or
/// smuggle flags, traversal, or shell metacharacters into generated scripts.
///
/// # Errors
///
/// Returns `ForjarError::Validation` when any required field is absent or invalid, when N01 is
/// violated (`url_auth: NONE` without valid `url_verify`), or when `state` is not `present` or
/// `absent`.
pub fn spec_of(resource: &Resource) -> Result<LambdaUrl, ForjarError> {
    validate_lambda_url_spec(&resource.lambda_url)?;
    let absent = match resource.state.as_deref() {
        None | Some("present") => false,
        Some("absent") => true,
        Some(other) => {
            return Err(ForjarError::validation(format!(
                "lambda_url: state '{other}' is not supported (must be present or absent)"
            )));
        }
    };
    let u = &resource.lambda_url;
    let auth = UrlAuth::parse(u.url_auth.as_deref().unwrap_or(DEFAULT_URL_AUTH))?;
    Ok(LambdaUrl {
        function: require_field(&u.url_function, "url_function")?,
        region: require_field(&u.url_region, "url_region")?,
        auth,
        verify: u.url_verify.clone(),
        qualifier: u.url_qualifier.clone(),
        absent,
    })
}
