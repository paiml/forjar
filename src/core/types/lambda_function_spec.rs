//! W08a (#1658): `lambda_function` declaration fields and their validation.
//!
//! Slice 1 of #1658: the standalone spec and its checks. Wiring into `Resource` and the
//! parser comes in the next slice. Every field is `lambda_`-prefixed; the renderer fixes
//! runtime `provided.al2023`, handler `bootstrap` and tracing `Active` (spec A02), so none
//! of them is configurable here.

use std::collections::BTreeMap;

use crate::core::error::ForjarError;

/// Declaration fields for a `lambda_function` resource.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LambdaSpec {
    /// Function name: 1-64 of `A-Za-z0-9_-`.
    pub lambda_function: Option<String>,
    /// AWS region, e.g. `us-east-1`.
    pub lambda_region: Option<String>,
    /// `x86_64` or `arm64`.
    pub lambda_arch: Option<String>,
    /// Relative path to the Cargo package that builds the function.
    pub lambda_crate: Option<String>,
    /// Cargo bin name inside that package.
    pub lambda_bin: Option<String>,
    /// Execution role: `arn:aws:iam::<12 digits>:role/<path+name>`.
    pub lambda_role: Option<String>,
    /// Memory in MB, 128..=10240. Defaults to 128.
    pub lambda_memory: Option<u32>,
    /// Timeout in seconds, 1..=900. Defaults to 30.
    pub lambda_timeout: Option<u32>,
    /// Alias moved to each new version. Defaults to `live`.
    pub lambda_alias: Option<String>,
    /// Environment variables. Keys: `[A-Za-z][A-Za-z0-9_]*`, never `AWS_`-prefixed.
    pub lambda_env: BTreeMap<String, String>,
}

/// Check a `lambda_function` declaration. Returns the first problem found, phrased for
/// the user. Absent optional fields take their defaults before the range check.
pub fn validate_lambda_spec(spec: &LambdaSpec) -> Result<(), ForjarError> {
    check_required(spec)?;
    check_name(spec.lambda_function.as_deref().unwrap_or_default())?;
    check_arch(spec.lambda_arch.as_deref().unwrap_or_default())?;
    check_role(spec.lambda_role.as_deref().unwrap_or_default())?;
    let memory = spec.lambda_memory.unwrap_or(128);
    if !(128..=10240).contains(&memory) {
        return Err(ForjarError::validation(format!(
            "lambda_memory {memory} must be 128..=10240"
        )));
    }
    let timeout = spec.lambda_timeout.unwrap_or(30);
    if !(1..=900).contains(&timeout) {
        return Err(ForjarError::validation(format!(
            "lambda_timeout {timeout} must be 1..=900"
        )));
    }
    spec.lambda_env.keys().try_for_each(|k| check_env_key(k))
}

fn check_required(spec: &LambdaSpec) -> Result<(), ForjarError> {
    let required = [
        ("lambda_function", &spec.lambda_function),
        ("lambda_region", &spec.lambda_region),
        ("lambda_arch", &spec.lambda_arch),
        ("lambda_crate", &spec.lambda_crate),
        ("lambda_bin", &spec.lambda_bin),
        ("lambda_role", &spec.lambda_role),
    ];
    match required.iter().find(|(_, v)| v.is_none()) {
        Some((key, _)) => Err(ForjarError::validation(format!("{key} is required"))),
        None => Ok(()),
    }
}

fn check_name(name: &str) -> Result<(), ForjarError> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(ForjarError::validation(format!(
            "lambda_function '{name}' must be 1-64 of A-Za-z0-9_-"
        )))
    }
}

fn check_arch(arch: &str) -> Result<(), ForjarError> {
    match arch {
        "x86_64" | "arm64" => Ok(()),
        other => Err(ForjarError::validation(format!(
            "lambda_arch '{other}' must be x86_64 or arm64"
        ))),
    }
}

fn check_role(role: &str) -> Result<(), ForjarError> {
    let ok = role
        .strip_prefix("arn:aws:iam::")
        .and_then(|rest| rest.split_once(":role/"))
        .is_some_and(|(account, path)| {
            account.len() == 12 && account.bytes().all(|b| b.is_ascii_digit()) && !path.is_empty()
        });
    if ok {
        Ok(())
    } else {
        Err(ForjarError::validation(format!(
            "lambda_role '{role}' must be arn:aws:iam::<12 digits>:role/<name>"
        )))
    }
}

fn check_env_key(key: &str) -> Result<(), ForjarError> {
    if key.starts_with("AWS_") {
        return Err(ForjarError::validation(format!(
            "lambda_env key '{key}' is reserved (AWS_)"
        )));
    }
    let mut chars = key.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
    if first_ok && chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        Ok(())
    } else {
        Err(ForjarError::validation(format!(
            "lambda_env key '{key}' is not a valid name"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok_spec() -> LambdaSpec {
        LambdaSpec {
            lambda_function: Some("gh-webhook-receiver".into()),
            lambda_region: Some("us-east-1".into()),
            lambda_arch: Some("arm64".into()),
            lambda_crate: Some("crates/receiver".into()),
            lambda_bin: Some("receiver".into()),
            lambda_role: Some("arn:aws:iam::123456789012:role/service/receiver".into()),
            ..Default::default()
        }
    }

    #[test]
    fn minimal_spec_is_valid() {
        assert_eq!(validate_lambda_spec(&ok_spec()), Ok(()));
    }

    #[test]
    fn function_name_limits() {
        let mut s = ok_spec();
        s.lambda_function = Some("a".repeat(64));
        assert!(validate_lambda_spec(&s).is_ok());
        s.lambda_function = Some("a".repeat(65));
        assert!(validate_lambda_spec(&s)
            .unwrap_err()
            .to_string()
            .contains("lambda_function"));
        s.lambda_function = Some("bad name".into());
        assert!(validate_lambda_spec(&s).is_err());
    }

    #[test]
    fn arch_is_closed_set() {
        let mut s = ok_spec();
        s.lambda_arch = Some("x86_64".into());
        assert!(validate_lambda_spec(&s).is_ok());
        s.lambda_arch = Some("riscv".into());
        assert!(validate_lambda_spec(&s)
            .unwrap_err()
            .to_string()
            .contains("lambda_arch"));
    }

    #[test]
    fn role_must_be_an_iam_role_arn() {
        let mut s = ok_spec();
        s.lambda_role = Some("arn:aws:iam::12345:role/x".into());
        assert!(validate_lambda_spec(&s)
            .unwrap_err()
            .to_string()
            .contains("lambda_role"));
        s.lambda_role = Some("arn:aws:iam::123456789012:user/x".into());
        assert!(validate_lambda_spec(&s).is_err());
    }

    #[test]
    fn memory_and_timeout_ranges_and_defaults() {
        let mut s = ok_spec();
        s.lambda_memory = Some(127);
        assert!(validate_lambda_spec(&s)
            .unwrap_err()
            .to_string()
            .contains("lambda_memory"));
        s.lambda_memory = Some(10240);
        assert!(validate_lambda_spec(&s).is_ok());
        s.lambda_timeout = Some(0);
        assert!(validate_lambda_spec(&s)
            .unwrap_err()
            .to_string()
            .contains("lambda_timeout"));
        s.lambda_timeout = Some(900);
        assert!(validate_lambda_spec(&s).is_ok());
    }

    #[test]
    fn env_keys_are_checked() {
        let mut s = ok_spec();
        s.lambda_env.insert("LOG_LEVEL".into(), "info".into());
        assert!(validate_lambda_spec(&s).is_ok());
        s.lambda_env.insert("AWS_REGION".into(), "x".into());
        assert!(validate_lambda_spec(&s)
            .unwrap_err()
            .to_string()
            .contains("AWS_"));
        s.lambda_env.clear();
        s.lambda_env.insert("1BAD".into(), "x".into());
        assert!(validate_lambda_spec(&s)
            .unwrap_err()
            .to_string()
            .contains("lambda_env"));
    }

    #[test]
    fn missing_required_field_is_named() {
        let mut s = ok_spec();
        s.lambda_crate = None;
        assert!(validate_lambda_spec(&s)
            .unwrap_err()
            .to_string()
            .contains("lambda_crate"));
    }
}
