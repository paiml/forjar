//! W08d (Refs #1621, Refs #1636): `lambda_url` declaration fields and validation.
//!
//! Flattened into `Resource`; every field skips serialising when unset, so no existing
//! desired-state hash moves. Enforces spec N01: `url_auth: NONE` (case-insensitive) is
//! refused unless `url_verify` names an approved request verifier (`github_hmac_sha256`).

use crate::core::error::ForjarError;

/// Default auth type when `url_auth` is unset: never unauthenticated.
pub const DEFAULT_URL_AUTH: &str = "AWS_IAM";

/// Approved verifier for public (`NONE`) function URLs (spec N01).
pub const VERIFY_GITHUB_HMAC_SHA256: &str = "github_hmac_sha256";

/// Validated AWS Lambda Function URL authentication mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlAuth {
    /// IAM-authenticated endpoint (`AWS_IAM`).
    AwsIam,
    /// Public endpoint (`NONE`); requires an approved `url_verify` (spec N01).
    None,
}

impl UrlAuth {
    /// Parse a case-insensitive auth type (`AWS_IAM` or `NONE`).
    pub fn parse(raw: &str) -> Result<Self, ForjarError> {
        if raw.eq_ignore_ascii_case("AWS_IAM") {
            Ok(Self::AwsIam)
        } else if raw.eq_ignore_ascii_case("NONE") {
            Ok(Self::None)
        } else {
            Err(ForjarError::validation(format!(
                "url_auth '{raw}' must be AWS_IAM or NONE"
            )))
        }
    }

    /// Canonical uppercase AWS CLI value (`AWS_IAM` or `NONE`).
    pub const fn as_aws(self) -> &'static str {
        match self {
            Self::AwsIam => "AWS_IAM",
            Self::None => "NONE",
        }
    }
}

/// Declaration fields for a `lambda_url` resource.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LambdaUrlSpec {
    /// Target Lambda function name: 1-64 of `A-Za-z0-9_-`, not starting with `-`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url_function: Option<String>,
    /// AWS region, e.g. `us-east-1`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url_region: Option<String>,
    /// Auth type: `AWS_IAM` (default) or `NONE` (case-insensitive).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url_auth: Option<String>,
    /// Request verifier required when `url_auth` is `NONE` (e.g. `github_hmac_sha256`, N01).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url_verify: Option<String>,
    /// Optional Lambda alias/qualifier bound to the URL (e.g. `live`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url_qualifier: Option<String>,
}

/// Validate a `lambda_url` declaration. Returns the first error found, phrased for the user.
///
/// Enforces:
/// - `url_function` required, 1-64 of `A-Za-z0-9_-`, no leading `-`
/// - `url_region` required, valid AWS region
/// - `url_auth` optional (defaults to `AWS_IAM`), must be `AWS_IAM` or `NONE` (case-insensitive)
/// - N01: `url_auth: NONE` requires `url_verify` set to an approved verifier (`github_hmac_sha256`)
/// - `url_verify`, when set, must be an approved verifier
/// - `url_qualifier`, when set, must be 1-128 of `A-Za-z0-9_-`, no leading `-`, not all digits
pub fn validate_lambda_url_spec(spec: &LambdaUrlSpec) -> Result<(), ForjarError> {
    let function = spec
        .url_function
        .as_deref()
        .ok_or_else(|| ForjarError::validation("url_function is required"))?;
    check_function_name(function)?;

    let region = spec
        .url_region
        .as_deref()
        .ok_or_else(|| ForjarError::validation("url_region is required"))?;
    check_region(region)?;

    let auth = UrlAuth::parse(spec.url_auth.as_deref().unwrap_or(DEFAULT_URL_AUTH))?;
    check_verify(auth, spec.url_verify.as_deref())?;

    if let Some(q) = spec.url_qualifier.as_deref() {
        check_qualifier(q)?;
    }
    Ok(())
}

fn ensure(ok: bool, message: impl FnOnce() -> String) -> Result<(), ForjarError> {
    if ok {
        Ok(())
    } else {
        Err(ForjarError::validation(message()))
    }
}

/// Non-empty, does not start with `-`, and made only of `A-Za-z0-9_-`.
fn is_safe_ident(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn check_function_name(name: &str) -> Result<(), ForjarError> {
    ensure(name.len() <= 64 && is_safe_ident(name), || {
        format!("url_function '{name}' must be 1-64 of A-Za-z0-9_- and not start with '-'")
    })
}

fn check_region(region: &str) -> Result<(), ForjarError> {
    ensure(crate::resources::s3_bucket::is_region(region), || {
        format!("url_region '{region}' is not an AWS region")
    })
}

fn check_verify(auth: UrlAuth, verify: Option<&str>) -> Result<(), ForjarError> {
    match (auth, verify) {
        (UrlAuth::None, None) => Err(ForjarError::validation(
            "url_auth NONE requires url_verify (e.g. github_hmac_sha256) per N01",
        )),
        (_, Some(v)) if v != VERIFY_GITHUB_HMAC_SHA256 => Err(ForjarError::validation(format!(
            "url_verify '{v}' is not supported (must be {VERIFY_GITHUB_HMAC_SHA256})"
        ))),
        _ => Ok(()),
    }
}

fn check_qualifier(qualifier: &str) -> Result<(), ForjarError> {
    let all_digits = qualifier.bytes().all(|b| b.is_ascii_digit());
    ensure(
        qualifier.len() <= 128 && is_safe_ident(qualifier) && !all_digits,
        || {
            format!(
                "url_qualifier '{qualifier}' must be 1-128 of A-Za-z0-9_-, not start with '-', and not be all digits"
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iam_spec() -> LambdaUrlSpec {
        LambdaUrlSpec {
            url_function: Some("gh-webhook-receiver".into()),
            url_region: Some("us-east-1".into()),
            url_auth: Some("AWS_IAM".into()),
            url_verify: None,
            url_qualifier: Some("live".into()),
        }
    }

    #[test]
    fn iam_spec_without_verify_is_valid() {
        assert_eq!(validate_lambda_url_spec(&iam_spec()), Ok(()));
    }

    #[test]
    fn default_auth_is_iam_and_valid_without_verify() {
        let mut s = iam_spec();
        s.url_auth = None;
        s.url_qualifier = None;
        assert_eq!(validate_lambda_url_spec(&s), Ok(()));
    }

    #[test]
    fn none_auth_requires_valid_verify_n01() {
        for raw in ["NONE", "none", "None"] {
            let mut s = iam_spec();
            s.url_auth = Some(raw.into());
            s.url_verify = None;
            let err = validate_lambda_url_spec(&s).unwrap_err().to_string();
            assert!(err.contains("N01"), "{raw}: {err}");

            s.url_verify = Some(VERIFY_GITHUB_HMAC_SHA256.into());
            assert_eq!(validate_lambda_url_spec(&s), Ok(()), "{raw}");
        }
    }

    #[test]
    fn rejects_unknown_verifier_even_on_iam() {
        let mut s = iam_spec();
        s.url_verify = Some("none; id".into());
        let err = validate_lambda_url_spec(&s).unwrap_err().to_string();
        assert!(err.contains("url_verify"), "{err}");
    }

    #[test]
    fn rejects_invalid_auth() {
        let mut s = iam_spec();
        s.url_auth = Some("PUBLIC".into());
        let err = validate_lambda_url_spec(&s).unwrap_err().to_string();
        assert!(err.contains("url_auth"), "{err}");
    }

    #[test]
    fn rejects_bad_function_names_and_injection() {
        for bad in [
            "",
            "-flag",
            "--function-name",
            "bad name",
            "../etc",
            "fn;id",
            "fn$(id)",
            &"a".repeat(65),
        ] {
            let mut s = iam_spec();
            s.url_function = Some(bad.into());
            let err = validate_lambda_url_spec(&s).unwrap_err().to_string();
            assert!(err.contains("url_function"), "{bad}: {err}");
        }
    }

    #[test]
    fn rejects_bad_regions() {
        for bad in ["", "us-east", "US-EAST-1", "us-east-1;id", "../us-east-1"] {
            let mut s = iam_spec();
            s.url_region = Some(bad.into());
            let err = validate_lambda_url_spec(&s).unwrap_err().to_string();
            assert!(err.contains("url_region"), "{bad}: {err}");
        }
    }

    #[test]
    fn rejects_bad_qualifiers() {
        for bad in [
            "",
            "123",
            "-flag",
            "$LATEST",
            "live;id",
            "../live",
            &"q".repeat(129),
        ] {
            let mut s = iam_spec();
            s.url_qualifier = Some(bad.into());
            let err = validate_lambda_url_spec(&s).unwrap_err().to_string();
            assert!(err.contains("url_qualifier"), "{bad}: {err}");
        }
    }

    #[test]
    fn missing_required_fields_are_rejected() {
        let mut s = iam_spec();
        s.url_function = None;
        assert!(validate_lambda_url_spec(&s)
            .unwrap_err()
            .to_string()
            .contains("url_function"));

        let mut s = iam_spec();
        s.url_region = None;
        assert!(validate_lambda_url_spec(&s)
            .unwrap_err()
            .to_string()
            .contains("url_region"));
    }

    #[test]
    fn url_auth_normalizes_case() {
        assert_eq!(UrlAuth::parse("aws_iam").unwrap().as_aws(), "AWS_IAM");
        assert_eq!(UrlAuth::parse("AWS_IAM").unwrap().as_aws(), "AWS_IAM");
        assert_eq!(UrlAuth::parse("none").unwrap().as_aws(), "NONE");
        assert_eq!(UrlAuth::parse("NONE").unwrap().as_aws(), "NONE");
    }
}
