//! End-to-end fake-CLI tests for `lambda_url::apply_script` and `state_query_script`.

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
fn apply_creates_iam_url_without_add_permission() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("aws.log");
    write_fake_aws(
        dir.path(),
        &format!(
            r#"printf '%s\n' "$*" >> '{}'
case "$2" in
  get-function-url-config) echo '(ResourceNotFoundException)' >&2; exit 254 ;;
  create-function-url-config) echo '{{"FunctionUrl":"https://abc.lambda-url.us-east-1.on.aws/"}}'; exit 0 ;;
  *) echo "unexpected $*" >&2; exit 9 ;;
esac"#,
            log.display()
        ),
    );
    let r = make_res("AWS_IAM", None, Some("live"), Some("present"));
    let out = run_with_fake_aws(&apply_script(&r), dir.path());
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout)
        .contains("lambda-url-created:gh-webhook-receiver:live"));
    let logged = std::fs::read_to_string(&log).expect("log");
    assert!(logged.contains("create-function-url-config"));
    assert!(logged.contains("--auth-type AWS_IAM"));
    assert!(logged.contains("--qualifier live"));
    assert!(!logged.contains("add-permission"));
}

#[test]
fn apply_creates_none_url_and_adds_public_permission_idempotently() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("aws.log");
    write_fake_aws(
        dir.path(),
        &format!(
            r#"printf '%s\n' "$*" >> '{}'
case "$2" in
  get-function-url-config) echo '(ResourceNotFoundException)' >&2; exit 254 ;;
  create-function-url-config) echo '{{}}'; exit 0 ;;
  add-permission) echo '(ResourceConflictException) already exists' >&2; exit 254 ;;
  *) echo "unexpected $*" >&2; exit 9 ;;
esac"#,
            log.display()
        ),
    );
    let r = make_res("none", Some(VERIFY_GITHUB_HMAC_SHA256), Some("live"), None);
    let out = run_with_fake_aws(&apply_script(&r), dir.path());
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let logged = std::fs::read_to_string(&log).expect("log");
    assert!(logged.contains("create-function-url-config"));
    assert!(logged.contains("--auth-type NONE"));
    assert!(logged.contains("add-permission"));
    assert!(logged.contains("--function-url-auth-type NONE"));
}

#[test]
fn apply_updates_on_auth_drift_and_makes_zero_writes_when_converged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("aws.log");
    write_fake_aws(
        dir.path(),
        &format!(
            r#"printf '%s\n' "$*" >> '{}'
case "$2" in
  get-function-url-config) printf 'AWS_IAM\thttps://abc.lambda-url.us-east-1.on.aws/\n'; exit 0 ;;
  update-function-url-config) echo '{{}}'; exit 0 ;;
  add-permission) echo '{{}}'; exit 0 ;;
  *) echo "unexpected $*" >&2; exit 9 ;;
esac"#,
            log.display()
        ),
    );
    // Auth drifted (live AWS_IAM vs declared NONE): updates + adds permission.
    let r_none = make_res("NONE", Some(VERIFY_GITHUB_HMAC_SHA256), Some("live"), None);
    let out = run_with_fake_aws(&apply_script(&r_none), dir.path());
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("lambda-url-updated"));
    let logged = std::fs::read_to_string(&log).expect("log");
    assert!(logged.contains("update-function-url-config"));
    assert!(logged.contains("add-permission"));

    // Converged (live AWS_IAM vs declared AWS_IAM): zero writes!
    std::fs::write(&log, "").expect("clear log");
    let r_iam = make_res("AWS_IAM", None, Some("live"), None);
    let out2 = run_with_fake_aws(&apply_script(&r_iam), dir.path());
    assert_eq!(out2.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out2.stdout).contains("lambda-url-unchanged"));
    let logged2 = std::fs::read_to_string(&log).expect("log2");
    assert!(!logged2.contains("create-function-url-config"));
    assert!(!logged2.contains("update-function-url-config"));
    assert!(!logged2.contains("add-permission"));
}

#[test]
fn apply_absent_deletes_when_present_and_noops_when_already_absent() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("aws.log");
    write_fake_aws(
        dir.path(),
        &format!(
            r#"printf '%s\n' "$*" >> '{}'
case "$2" in
  get-function-url-config) printf 'AWS_IAM\thttps://abc.lambda-url.us-east-1.on.aws/\n'; exit 0 ;;
  delete-function-url-config) exit 0 ;;
  *) echo "unexpected $*" >&2; exit 9 ;;
esac"#,
            log.display()
        ),
    );
    let r = make_res("AWS_IAM", None, Some("live"), Some("absent"));
    let out = run_with_fake_aws(&apply_script(&r), dir.path());
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("lambda-url-deleted"));
    assert!(std::fs::read_to_string(&log)
        .expect("log")
        .contains("delete-function-url-config"));

    // Already absent -> zero writes.
    std::fs::write(&log, "").expect("clear log");
    write_fake_aws(
        dir.path(),
        &format!(
            r#"printf '%s\n' "$*" >> '{}'
echo '(ResourceNotFoundException)' >&2; exit 254"#,
            log.display()
        ),
    );
    let out2 = run_with_fake_aws(&apply_script(&r), dir.path());
    assert_eq!(out2.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out2.stdout).contains("lambda-url-absent"));
    assert!(!std::fs::read_to_string(&log)
        .expect("log2")
        .contains("delete-function-url-config"));
}

#[test]
fn state_query_reports_present_absent_and_errors_with_exit_3() {
    let dir = tempfile::tempdir().expect("tempdir");
    let r = make_res("AWS_IAM", None, Some("live"), None);

    write_fake_aws(
        dir.path(),
        "printf 'AWS_IAM\\thttps://abc.lambda-url.us-east-1.on.aws/\\n'",
    );
    let out = run_with_fake_aws(&state_query_script(&r), dir.path());
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.trim(),
        "function=gh-webhook-receiver qualifier=live present=yes auth_type=AWS_IAM url=https://abc.lambda-url.us-east-1.on.aws/"
    );

    write_fake_aws(
        dir.path(),
        "echo '(ResourceNotFoundException)' >&2; exit 254",
    );
    let out2 = run_with_fake_aws(&state_query_script(&r), dir.path());
    assert_eq!(out2.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out2.stdout).trim(),
        "function=gh-webhook-receiver qualifier=live present=no"
    );

    write_fake_aws(dir.path(), "echo '(AccessDeniedException)' >&2; exit 254");
    let out3 = run_with_fake_aws(&state_query_script(&r), dir.path());
    assert_eq!(out3.status.code(), Some(3));
    assert!(out3.stdout.is_empty());
}

#[test]
fn apply_converged_none_heals_missing_permission_and_noops_when_present() {
    let dir = tempfile::tempdir().expect("tempdir");
    let log = dir.path().join("aws.log");
    let r = make_res("NONE", Some(VERIFY_GITHUB_HMAC_SHA256), Some("live"), None);

    // Partial-failure recovery: URL exists with NONE, but permission missing -> re-adds permission.
    write_fake_aws(
        dir.path(),
        &format!(
            r#"printf '%s\n' "$*" >> '{}'
case "$2" in
  get-function-url-config) printf 'NONE\thttps://abc.lambda-url.us-east-1.on.aws/\n'; exit 0 ;;
  get-policy) echo '(ResourceNotFoundException)' >&2; exit 254 ;;
  add-permission) echo '{{}}'; exit 0 ;;
  *) echo "unexpected $*" >&2; exit 9 ;;
esac"#,
            log.display()
        ),
    );
    let out = run_with_fake_aws(&apply_script(&r), dir.path());
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("lambda-url-updated"));
    let logged = std::fs::read_to_string(&log).expect("log");
    assert!(logged.contains("get-policy"));
    assert!(logged.contains("add-permission"));
    assert!(!logged.contains("update-function-url-config"));

    // Converged NONE with permission present -> zero writes!
    std::fs::write(&log, "").expect("clear");
    write_fake_aws(
        dir.path(),
        &format!(
            r#"printf '%s\n' "$*" >> '{}'
case "$2" in
  get-function-url-config) printf 'NONE\thttps://abc.lambda-url.us-east-1.on.aws/\n'; exit 0 ;;
  get-policy) printf '{{"Statement":[{{"Sid":"forjar-lambda-url-public"}}]}}\n'; exit 0 ;;
  *) echo "unexpected $*" >&2; exit 9 ;;
esac"#,
            log.display()
        ),
    );
    let out2 = run_with_fake_aws(&apply_script(&r), dir.path());
    assert_eq!(out2.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out2.stdout).contains("lambda-url-unchanged"));
    let logged2 = std::fs::read_to_string(&log).expect("log2");
    assert!(logged2.contains("get-policy"));
    assert!(!logged2.contains("add-permission"));
}
