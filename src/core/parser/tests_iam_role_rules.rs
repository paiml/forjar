//! FJ-CODEBUILD-001 row 1b: one fixture per validator condition that the first
//! fixture file does not reach. Refusals go through `refused` and assert the reason.

use super::iam_role_validate::validate_iam_role_resource;
use super::tests_iam_role_validate::{refused, role, stmt, with_statement, ACCOUNT};
use crate::core::types::*;

fn accepted(r: &Resource) -> bool {
    validate_iam_role_resource("role", r).is_ok()
}

#[test]
fn an_inline_policy_without_a_name_is_refused() {
    let mut r = role();
    r.cloud.iam.inline_policies[0].name = String::new();
    assert!(refused(&r).contains("must be named"));
}

#[test]
fn a_role_without_a_name_is_refused() {
    let mut r = role();
    r.cloud.iam.role = None;
    assert!(refused(&r).contains("role name is required"));
    r.cloud.iam.role = Some(String::new());
    assert!(refused(&r).contains("role name is required"));
}

#[test]
fn a_deny_statement_is_accepted() {
    let r = with_statement(stmt(
        "Deny",
        "logs:PutLogEvents",
        &format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x"),
    ));
    assert!(accepted(&r));
}

#[test]
fn an_effect_other_than_exact_allow_or_deny_is_refused() {
    let r = with_statement(stmt(
        "allow",
        "logs:PutLogEvents",
        &format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x"),
    ));
    assert!(refused(&r).contains("Allow or Deny"));
}

#[test]
fn a_template_marker_in_a_statement_effect_is_refused() {
    let r = with_statement(stmt(
        "{{x}}",
        "logs:PutLogEvents",
        &format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x"),
    ));
    assert!(refused(&r).contains("template"));
}

#[test]
fn a_path_of_slash_is_accepted() {
    let mut r = role();
    r.cloud.iam.path = Some("/".into());
    assert!(accepted(&r));
}

#[test]
fn a_single_segment_path_with_one_character_is_accepted() {
    let mut r = role();
    r.cloud.iam.path = Some("/a/".into());
    assert!(accepted(&r));
}

#[test]
fn a_path_that_is_empty_or_empty_segment_or_lacks_the_trailing_slash_is_refused() {
    let mut r = role();
    r.cloud.iam.path = Some(String::new());
    assert!(refused(&r).contains("iam_path"));
    r.cloud.iam.path = Some("//".into());
    assert!(refused(&r).contains("iam_path"));
    r.cloud.iam.path = Some("/service".into());
    assert!(refused(&r).contains("iam_path"));
}

#[test]
fn a_session_length_is_accepted_without_a_value() {
    let mut r = role();
    r.cloud.iam.max_session_duration = None;
    assert!(accepted(&r));
}

#[test]
fn state_present_is_accepted() {
    let mut r = role();
    r.state = Some("present".into());
    assert!(accepted(&r));
}

#[test]
fn a_trust_entry_with_an_empty_name_or_a_wildcard_is_refused() {
    let mut r = role();
    r.cloud.iam.trust = vec![".amazonaws.com".into()];
    assert!(refused(&r).contains("service principal"));
    r.cloud.iam.trust = vec!["*.amazonaws.com".into()];
    assert!(refused(&r).contains("service principal"));
}

#[test]
fn a_resource_in_an_undeclared_account_is_refused_when_the_account_is_unset() {
    let mut r = with_statement(stmt(
        "Allow",
        "logs:PutLogEvents",
        &format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x"),
    ));
    r.cloud.aws.aws_account = None;
    assert!(refused(&r).contains("not aws_account"));
}

#[test]
fn an_action_with_a_question_mark_wildcard_is_refused() {
    let r = with_statement(stmt(
        "Allow",
        "logs:PutLog?",
        &format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x"),
    ));
    assert!(refused(&r).contains("wildcard"));
}

#[test]
fn an_action_with_an_empty_service_or_an_empty_name_is_refused() {
    let arn = format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x");
    let r = with_statement(stmt("Allow", ":PutLogEvents", &arn));
    assert!(refused(&r).contains("service:Action"));
    let r = with_statement(stmt("Allow", "logs:", &arn));
    assert!(refused(&r).contains("service:Action"));
}

#[test]
fn a_resource_that_is_not_an_arn_with_five_or_four_parts_is_refused() {
    let r = with_statement(stmt(
        "Allow",
        "logs:PutLogEvents",
        &format!("arn:aws:logs:us-east-1:{ACCOUNT}"),
    ));
    assert!(refused(&r).contains("is not an ARN"));
    let r = with_statement(stmt("Allow", "logs:PutLogEvents", "arn:aws"));
    assert!(refused(&r).contains("is not an ARN"));
}

#[test]
fn a_resource_with_a_non_arn_prefix_and_six_parts_is_refused() {
    let r = with_statement(stmt(
        "Allow",
        "logs:PutLogEvents",
        &format!("x:aws:logs:us-east-1:{ACCOUNT}:log-group:/x"),
    ));
    assert!(refused(&r).contains("is not an ARN"));
}

#[test]
fn a_single_brace_is_not_a_template_marker() {
    let mut r = role();
    r.cloud.iam.description = Some("fleet {x}".into());
    assert!(accepted(&r));
}
