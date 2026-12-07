//! W08a (#1658): `lambda_function` declaration fields and their validation.
//!
//! Flattened into `Resource`; every field skips serialising when unset, so no existing
//! desired-state hash moves. Every field is `lambda_`-prefixed; the renderer fixes
//! runtime `provided.al2023`, handler `bootstrap` and tracing `Active` (spec A02), so none
//! of them is configurable here.

use std::collections::BTreeMap;

use crate::core::error::ForjarError;

/// Declaration fields for a `lambda_function` resource.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LambdaSpec {
    /// Function name: 1-64 of `A-Za-z0-9_-`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lambda_function: Option<String>,
    /// AWS region, e.g. `us-east-1`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lambda_region: Option<String>,
    /// `x86_64` or `arm64`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lambda_arch: Option<String>,
    /// Relative path to the Cargo package that builds the function.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lambda_crate: Option<String>,
    /// Cargo bin name inside that package.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lambda_bin: Option<String>,
    /// Execution role: `arn:aws:iam::<12 digits>:role/<path+name>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lambda_role: Option<String>,
    /// Memory in MB, 128..=10240. Defaults to 128.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lambda_memory: Option<u32>,
    /// Timeout in seconds, 1..=900. Defaults to 30.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lambda_timeout: Option<u32>,
    /// Alias moved to each new version. Defaults to `live`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lambda_alias: Option<String>,
    /// Environment variables. Keys: `[A-Za-z][A-Za-z0-9_]*`, never `AWS_`-prefixed.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lambda_env: BTreeMap<String, String>,
}

/// Memory in MB when `lambda_memory` is unset.
pub const DEFAULT_MEMORY: u32 = 128;
/// Timeout in seconds when `lambda_timeout` is unset.
pub const DEFAULT_TIMEOUT: u32 = 30;
/// Alias when `lambda_alias` is unset.
pub const DEFAULT_ALIAS: &str = "live";

/// Check a `lambda_function` declaration. Returns the first problem found, phrased for
/// the user. Absent optional fields take their defaults before the range check.
pub fn validate_lambda_spec(spec: &LambdaSpec) -> Result<(), ForjarError> {
    check_required(spec)?;
    check_name(spec.lambda_function.as_deref().unwrap_or_default())?;
    check_region(spec.lambda_region.as_deref().unwrap_or_default())?;
    check_arch(spec.lambda_arch.as_deref().unwrap_or_default())?;
    check_crate(spec.lambda_crate.as_deref().unwrap_or_default())?;
    check_bin(spec.lambda_bin.as_deref().unwrap_or_default())?;
    check_role(spec.lambda_role.as_deref().unwrap_or_default())?;
    let memory = spec.lambda_memory.unwrap_or(DEFAULT_MEMORY);
    if !(128..=10240).contains(&memory) {
        return Err(ForjarError::validation(format!(
            "lambda_memory {memory} must be 128..=10240"
        )));
    }
    let timeout = spec.lambda_timeout.unwrap_or(DEFAULT_TIMEOUT);
    if !(1..=900).contains(&timeout) {
        return Err(ForjarError::validation(format!(
            "lambda_timeout {timeout} must be 1..=900"
        )));
    }
    check_alias(spec.lambda_alias.as_deref().unwrap_or(DEFAULT_ALIAS))?;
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

/// Non-empty and made only of `A-Za-z0-9_-`.
fn is_word(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn ensure(ok: bool, message: impl FnOnce() -> String) -> Result<(), ForjarError> {
    if ok {
        Ok(())
    } else {
        Err(ForjarError::validation(message()))
    }
}

fn check_name(name: &str) -> Result<(), ForjarError> {
    ensure(name.len() <= 64 && is_word(name), || {
        format!("lambda_function '{name}' must be 1-64 of A-Za-z0-9_-")
    })
}

fn check_region(region: &str) -> Result<(), ForjarError> {
    ensure(crate::resources::s3_bucket::is_region(region), || {
        format!("lambda_region '{region}' is not an AWS region")
    })
}

fn is_crate_segment(seg: &str) -> bool {
    !seg.is_empty()
        && seg != ".."
        && seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn check_crate(path: &str) -> Result<(), ForjarError> {
    let ok = !path.is_empty() && !path.starts_with('-') && path.split('/').all(is_crate_segment);
    ensure(ok, || {
        format!("lambda_crate '{path}' must be a safe relative path")
    })
}

fn check_bin(bin: &str) -> Result<(), ForjarError> {
    ensure(is_word(bin), || {
        format!("lambda_bin '{bin}' must be a cargo bin name (A-Za-z0-9_-)")
    })
}

fn check_alias(alias: &str) -> Result<(), ForjarError> {
    let numeric = alias.bytes().all(|b| b.is_ascii_digit());
    ensure(alias.len() <= 128 && is_word(alias) && !numeric, || {
        format!("lambda_alias '{alias}' must be 1-128 of A-Za-z0-9_-, not all digits")
    })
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
            account.len() == 12 && account.bytes().all(|b| b.is_ascii_digit()) && is_role_path(path)
        });
    if ok {
        Ok(())
    } else {
        Err(ForjarError::validation(format!(
            "lambda_role '{role}' must be arn:aws:iam::<12 digits>:role/<name>"
        )))
    }
}

/// IAM path and role name: no empty segments, leading/trailing `/` or `//`, only IAM characters.
fn is_role_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.ends_with('/')
        && !path.contains("//")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+=,.@_/-".contains(&b))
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
        for bad in [
            "arn:aws:iam::12345:role/x",
            "arn:aws:iam::123456789012:user/x",
            "arn:aws:iam::123456789012:role/",
            "arn:aws:iam::123456789012:role/foo/",
            "arn:aws:iam::123456789012:role//foo",
            "arn:aws:iam::123456789012:role/a//b",
        ] {
            s.lambda_role = Some(bad.into());
            let err = validate_lambda_spec(&s).unwrap_err().to_string();
            assert!(err.contains("lambda_role"), "{bad}: {err}");
        }
    }

    #[test]
    fn crate_path_rejects_traversal_flags_and_shell_metacharacters() {
        for good in [".", "./crates/receiver", "crates/my-crate_1.0", "receiver"] {
            let mut s = ok_spec();
            s.lambda_crate = Some(good.into());
            assert_eq!(validate_lambda_spec(&s), Ok(()), "{good}");
        }
        for bad in [
            "",
            "/abs",
            "/abs/path",
            "crates/",
            "crates//receiver",
            "..",
            "../outside",
            "crates/../../etc",
            "crates/..",
            "-p",
            "--manifest-path",
            "crates/foo bar",
            "crates/foo\tbar",
            "crates/foo\nbar",
            "crates/foo\rbar",
            "crates/foo\0bar",
            "crates/foo;id",
            "crates/$(id)",
            "crates/`id`",
            "crates/foo|bar",
            "crates/foo&bar",
            "crates/foo>bar",
            "crates/foo<bar",
            "crates/foo'bar",
            "crates/foo\"bar",
            "crates/foo(bar)",
            "C:\\crates\\foo",
        ] {
            let mut s = ok_spec();
            s.lambda_crate = Some(bad.into());
            let err = validate_lambda_spec(&s).unwrap_err().to_string();
            assert!(err.contains("lambda_crate"), "{bad:?}: {err}");
        }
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
    fn region_crate_bin_alias_and_role_name_are_checked() {
        type Set = fn(&mut LambdaSpec);
        let cases: [(Set, &str); 7] = [
            (
                |s| s.lambda_region = Some("useast1".into()),
                "lambda_region",
            ),
            (|s| s.lambda_crate = Some("/abs".into()), "lambda_crate"),
            (|s| s.lambda_crate = Some(String::new()), "lambda_crate"),
            (|s| s.lambda_bin = Some("a b".into()), "lambda_bin"),
            (|s| s.lambda_alias = Some("7".into()), "lambda_alias"),
            (|s| s.lambda_alias = Some("a".repeat(129)), "lambda_alias"),
            (
                |s| s.lambda_role = Some("arn:aws:iam::123456789012:role/*".into()),
                "lambda_role",
            ),
        ];
        for (set, field) in cases {
            let mut s = ok_spec();
            set(&mut s);
            let err = validate_lambda_spec(&s).unwrap_err().to_string();
            assert!(err.contains(field), "{field}: {err}");
        }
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
