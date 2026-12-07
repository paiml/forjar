//! End-to-end fake-CLI tests for `lambda_url::check_script`.

use super::*;
use crate::core::types::{LambdaUrlSpec, Resource, ResourceType, VERIFY_GITHUB_HMAC_SHA256};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

fn write_fake_aws(dir: &Path, body: &str) {
    let p = dir.join("aws");
    std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).expect("write fake aws");
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("chmod fake aws");
}

fn run_with_fake_aws(script: &str, bin_dir: &Path) -> Output {
    let path_env = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    Command::new("sh")
        .arg("-c")
        .arg(script)
        .env("PATH", path_env)
        .output()
        .expect("run sh")
}

fn make_res(
    auth: &str,
    verify: Option<&str>,
    qualifier: Option<&str>,
    state: Option<&str>,
) -> Resource {
    Resource {
        resource_type: ResourceType::LambdaUrl,
        state: state.map(Into::into),
        lambda_url: LambdaUrlSpec {
            url_function: Some("gh-webhook-receiver".into()),
            url_region: Some("us-east-1".into()),
            url_auth: Some(auth.into()),
            url_verify: verify.map(Into::into),
            url_qualifier: qualifier.map(Into::into),
        },
        ..Default::default()
    }
}

#[test]
fn check_present_exits_0_when_auth_matches() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("aws.log");
    write_fake_aws(
        dir.path(),
        &format!(
            "printf '%s\\n' \"$*\" >> '{}'\nprintf 'AWS_IAM\\thttps://abc.lambda-url.us-east-1.on.aws/\\n'",
            log.display()
        ),
    );
    let r = make_res("AWS_IAM", None, Some("live"), Some("present"));
    let out = run_with_fake_aws(&check_script(&r), dir.path());
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("lambda-url-auth-match:gh-webhook-receiver:live"),
        "{stdout}"
    );
    let logged = std::fs::read_to_string(&log).expect("read log");
    assert!(logged.contains("get-function-url-config"));
    assert!(logged.contains("--qualifier live"));
}

#[test]
fn check_present_exits_1_on_auth_drift() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_fake_aws(
        dir.path(),
        "printf 'AWS_IAM\\thttps://abc.lambda-url.us-east-1.on.aws/\\n'",
    );
    let r = make_res("NONE", Some(VERIFY_GITHUB_HMAC_SHA256), Some("live"), None);
    let out = run_with_fake_aws(&check_script(&r), dir.path());
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("lambda-url-auth-drift:gh-webhook-receiver:live"),
        "{stdout}"
    );
}

#[test]
fn check_present_exits_1_when_missing() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_fake_aws(
        dir.path(),
        "echo 'An error occurred (ResourceNotFoundException) when calling the GetFunctionUrlConfig operation' >&2; exit 254",
    );
    let r = make_res("AWS_IAM", None, None, Some("present"));
    let out = run_with_fake_aws(&check_script(&r), dir.path());
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("lambda-url-absent:gh-webhook-receiver"),
        "{stdout}"
    );
}

#[test]
fn check_absent_exits_0_when_missing_and_1_when_present() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_fake_aws(
        dir.path(),
        "echo 'An error occurred (ResourceNotFoundException) when calling GetFunctionUrlConfig' >&2; exit 254",
    );
    let r = make_res("AWS_IAM", None, Some("live"), Some("absent"));
    let out = run_with_fake_aws(&check_script(&r), dir.path());
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("lambda-url-absent"));

    write_fake_aws(
        dir.path(),
        "printf 'AWS_IAM\\thttps://abc.lambda-url.us-east-1.on.aws/\\n'",
    );
    let out2 = run_with_fake_aws(&check_script(&r), dir.path());
    assert_eq!(out2.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out2.stdout).contains("lambda-url-present"));
}

#[test]
fn check_exits_3_on_aws_access_denied_or_malformed_output() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_fake_aws(
        dir.path(),
        "echo 'An error occurred (AccessDeniedException) when calling GetFunctionUrlConfig' >&2; exit 254",
    );
    let r = make_res("AWS_IAM", None, Some("live"), Some("present"));
    let out = run_with_fake_aws(&check_script(&r), dir.path());
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out.stderr).contains("lambda-url-lookup-failed"));

    write_fake_aws(dir.path(), "printf 'ONLY_ONE_FIELD\\n'");
    let out2 = run_with_fake_aws(&check_script(&r), dir.path());
    assert_eq!(out2.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out2.stderr).contains("lambda-url-config-malformed"));
}

#[test]
fn check_none_auth_detects_missing_present_and_error_public_permission() {
    let dir = tempfile::tempdir().expect("tempdir");
    let r = make_res("NONE", Some(VERIFY_GITHUB_HMAC_SHA256), Some("live"), None);

    // URL auth is NONE, but public permission statement is missing -> exit 1 drift.
    write_fake_aws(
        dir.path(),
        r#"case "$2" in
  get-function-url-config) printf 'NONE\thttps://abc.lambda-url.us-east-1.on.aws/\n'; exit 0 ;;
  get-policy) echo '(ResourceNotFoundException)' >&2; exit 254 ;;
  *) exit 9 ;;
esac"#,
    );
    let out = run_with_fake_aws(&check_script(&r), dir.path());
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("lambda-url-public-perm-missing"));

    // Both URL auth NONE and statement present -> exit 0 match.
    write_fake_aws(
        dir.path(),
        r#"case "$2" in
  get-function-url-config) printf 'NONE\thttps://abc.lambda-url.us-east-1.on.aws/\n'; exit 0 ;;
  get-policy) printf '{"Statement":[{"Sid":"forjar-lambda-url-public"}]}\n'; exit 0 ;;
  *) exit 9 ;;
esac"#,
    );
    let out2 = run_with_fake_aws(&check_script(&r), dir.path());
    assert_eq!(out2.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out2.stdout).contains("lambda-url-public-perm-match"));

    // get-policy AccessDenied -> exit 3 error.
    write_fake_aws(
        dir.path(),
        r#"case "$2" in
  get-function-url-config) printf 'NONE\thttps://abc.lambda-url.us-east-1.on.aws/\n'; exit 0 ;;
  get-policy) echo '(AccessDeniedException)' >&2; exit 254 ;;
  *) exit 9 ;;
esac"#,
    );
    let out3 = run_with_fake_aws(&check_script(&r), dir.path());
    assert_eq!(out3.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&out3.stderr).contains("get-policy-failed"));
}
