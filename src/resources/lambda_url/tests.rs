//! Unit tests for `lambda_url` spec validation, N01 enforcement, and generated scripts.

use super::*;
use crate::core::types::{
    LambdaUrlSpec, Resource, ResourceType, UrlAuth, VERIFY_GITHUB_HMAC_SHA256,
};

fn iam_resource() -> Resource {
    Resource {
        resource_type: ResourceType::LambdaUrl,
        lambda_url: LambdaUrlSpec {
            url_function: Some("gh-webhook-receiver".into()),
            url_region: Some("us-east-1".into()),
            url_auth: Some("AWS_IAM".into()),
            url_verify: None,
            url_qualifier: Some("live".into()),
        },
        ..Default::default()
    }
}

#[test]
fn spec_of_accepts_iam_without_verify() {
    let s = spec_of(&iam_resource()).expect("valid IAM spec");
    assert_eq!(s.function, "gh-webhook-receiver");
    assert_eq!(s.region, "us-east-1");
    assert_eq!(s.auth, UrlAuth::AwsIam);
    assert_eq!(s.verify, None);
    assert_eq!(s.qualifier.as_deref(), Some("live"));
    assert!(!s.absent);
}

#[test]
fn spec_of_enforces_n01_for_none_auth() {
    let mut r = iam_resource();
    r.lambda_url.url_auth = Some("NONE".into());
    r.lambda_url.url_verify = None;
    let err = spec_of(&r).unwrap_err().to_string();
    assert!(err.contains("N01"), "{err}");

    r.lambda_url.url_auth = Some("none".into());
    r.lambda_url.url_verify = Some(VERIFY_GITHUB_HMAC_SHA256.into());
    let s = spec_of(&r).expect("verified NONE spec");
    assert_eq!(s.auth, UrlAuth::None);
    assert_eq!(s.verify.as_deref(), Some(VERIFY_GITHUB_HMAC_SHA256));
}

#[test]
fn spec_of_accepts_absent_and_rejects_unknown_state() {
    let mut r = iam_resource();
    r.state = Some("absent".into());
    assert!(spec_of(&r).expect("absent").absent);

    r.state = Some("running".into());
    let err = spec_of(&r).unwrap_err().to_string();
    assert!(err.contains("running"), "{err}");
}

#[test]
fn invalid_spec_refuses_with_exit_3_in_all_phases() {
    let mut r = iam_resource();
    r.lambda_url.url_auth = Some("NONE".into());
    r.lambda_url.url_verify = None;

    for script in [check_script(&r), apply_script(&r), state_query_script(&r)] {
        assert!(script.contains("REFUSED:"), "{script}");
        assert!(script.contains("exit 3"), "{script}");
        assert!(!script.contains("aws lambda"), "{script}");
    }
}

#[test]
fn scripts_use_literal_grep_fq_and_include_qualifier_only_when_set() {
    let with_q = iam_resource();
    let check_q = check_script(&with_q);
    assert!(check_q.contains("grep -Fq '(ResourceNotFoundException)'"));
    assert!(check_q.contains("--qualifier 'live'"));

    let mut no_q = iam_resource();
    no_q.lambda_url.url_qualifier = None;
    let check_no_q = check_script(&no_q);
    assert!(!check_no_q.contains("--qualifier"));
    assert!(!apply_script(&no_q).contains("--qualifier"));
    assert!(!state_query_script(&no_q).contains("--qualifier"));
}

#[test]
fn apply_script_includes_add_permission_only_for_none_auth() {
    let iam_apply = apply_script(&iam_resource());
    assert!(!iam_apply.contains("add-permission"));
    assert!(iam_apply.contains("--auth-type 'AWS_IAM'"));

    let mut pub_r = iam_resource();
    pub_r.lambda_url.url_auth = Some("none".into());
    pub_r.lambda_url.url_verify = Some(VERIFY_GITHUB_HMAC_SHA256.into());
    let pub_apply = apply_script(&pub_r);
    assert!(pub_apply.contains("--auth-type 'NONE'"));
    assert!(pub_apply.contains("add-permission"));
    assert!(pub_apply.contains("--function-url-auth-type 'NONE'"));
    assert!(pub_apply.contains("grep -Fq '(ResourceConflictException)'"));
}

#[test]
fn state_query_prints_the_declared_qualifier_in_both_branches() {
    let mut r = iam_resource();
    r.lambda_url.url_qualifier = Some("prod-2".into());
    let s = state_query_script(&r);
    assert!(
        s.contains(r"qualifier=%s present=no\n' 'gh-webhook-receiver' 'prod-2'"),
        "{s}"
    );
    assert!(
        s.contains(
            r"qualifier=%s present=yes auth_type=%s url=%s\n' 'gh-webhook-receiver' 'prod-2'"
        ),
        "{s}"
    );
}

#[test]
fn state_query_falls_back_to_the_word_none_without_a_qualifier() {
    let mut r = iam_resource();
    r.lambda_url.url_qualifier = None;
    let s = state_query_script(&r);
    assert!(
        s.contains(r"qualifier=%s present=no\n' 'gh-webhook-receiver' 'none'"),
        "{s}"
    );
    assert!(
        s.contains(r"qualifier=%s present=yes auth_type=%s url=%s\n' 'gh-webhook-receiver' 'none'"),
        "{s}"
    );
}
