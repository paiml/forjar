//! FJ-CODEBUILD-001 row 1b: validator-level fixtures. Each refusal asserts its reason text.

use super::iam_role_validate::validate_iam_role_resource;
use crate::core::types::*;

pub(super) const ACCOUNT: &str = "123456789012";

/// A valid `iam_role`: one exact-ARN statement in the declared account.
pub(super) fn role() -> Resource {
    let mut r = Resource {
        resource_type: ResourceType::IamRole,
        machine: MachineTarget::Single("localhost".to_string()),
        ..Resource::default()
    };
    r.cloud.iam.role = Some("fleet-webhook".into());
    r.cloud.aws.aws_account = Some(ACCOUNT.into());
    r.cloud.aws.aws_region = Some("us-east-1".into());
    r.cloud.iam.inline_policies = vec![IamInlinePolicy {
        name: "logs".into(),
        statements: vec![stmt(
            "Allow",
            "logs:PutLogEvents",
            &format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x"),
        )],
    }];
    r
}

pub(super) fn stmt(effect: &str, action: &str, resource: &str) -> IamStatement {
    IamStatement {
        effect: effect.into(),
        actions: vec![action.into()],
        resources: vec![resource.into()],
    }
}

/// The refusal reason of `r`, or panic if it is accepted. The reason also goes
/// through `into_untyped`, whose debug assertion fails when the message would
/// classify as another exit class.
pub(super) fn refused(r: &Resource) -> String {
    match validate_iam_role_resource("role", r) {
        Ok(()) => panic!("expected a refusal, got Ok"),
        Err(e) => {
            let reason = e.message().to_string();
            assert_eq!(e.clone().into_untyped(), reason);
            reason
        }
    }
}

pub(super) fn with_statement(s: IamStatement) -> Resource {
    let mut r = role();
    r.cloud.iam.inline_policies[0].statements = vec![s];
    r
}

#[test]
fn a_valid_role_is_accepted() {
    assert!(validate_iam_role_resource("role", &role()).is_ok());
}

#[test]
fn a_path_that_is_not_slash_or_slash_segment_slash_is_refused() {
    let mut r = role();
    r.cloud.iam.path = Some("service/".into());
    assert!(refused(&r).contains("iam_path"));
    r.cloud.iam.path = Some("/a/b/".into());
    assert!(refused(&r).contains("iam_path"));
    r.cloud.iam.path = Some("/service/".into());
    assert!(validate_iam_role_resource("role", &r).is_ok());
}

#[test]
fn a_session_outside_3600_to_43200_is_refused() {
    let mut r = role();
    r.cloud.iam.max_session_duration = Some(3599);
    assert!(refused(&r).contains("iam_max_session_duration"));
    r.cloud.iam.max_session_duration = Some(43201);
    assert!(refused(&r).contains("iam_max_session_duration"));
    r.cloud.iam.max_session_duration = Some(3600);
    assert!(validate_iam_role_resource("role", &r).is_ok());
}

#[test]
fn a_trust_entry_that_is_not_a_service_principal_is_refused() {
    let mut r = role();
    r.cloud.iam.trust = vec!["ec2.example.com".into()];
    assert!(refused(&r).contains("service principal"));
    r.cloud.iam.trust = vec!["codebuild.amazonaws.com".into()];
    assert!(validate_iam_role_resource("role", &r).is_ok());
}

#[test]
fn a_managed_policy_arn_is_refused() {
    let mut r = role();
    r.cloud.iam.managed_policy_arns = vec!["arn:aws:iam::aws:policy/ReadOnlyAccess".into()];
    assert!(refused(&r).contains("managed policy"));
}

#[test]
fn a_wildcard_action_is_refused() {
    let r = with_statement(stmt(
        "Allow",
        "iam:*",
        &format!("arn:aws:iam::{ACCOUNT}:role/x"),
    ));
    assert!(refused(&r).contains("wildcard"), "{}", refused(&r));
}

#[test]
fn an_action_without_service_prefix_is_refused() {
    let r = with_statement(stmt(
        "Allow",
        "PutLogEvents",
        &format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x"),
    ));
    assert!(refused(&r).contains("service:Action"));
}

#[test]
fn a_wildcard_resource_arn_is_refused() {
    let r = with_statement(stmt("Allow", "logs:PutLogEvents", "*"));
    assert!(refused(&r).contains("wildcard"), "{}", refused(&r));
    let r = with_statement(stmt(
        "Allow",
        "logs:PutLogEvents",
        "arn:aws:logs:us-east-1:*:log-group:/x",
    ));
    assert!(refused(&r).contains("wildcard"), "{}", refused(&r));
    let r = with_statement(stmt(
        "Allow",
        "logs:PutLogEvents",
        "arn:aws:logs:us-east-1:123456789012:log-group:/x:*",
    ));
    assert!(refused(&r).contains("wildcard"), "{}", refused(&r));
}

#[test]
fn a_resource_in_another_account_is_refused() {
    let r = with_statement(stmt(
        "Allow",
        "logs:PutLogEvents",
        "arn:aws:logs:us-east-1:210987654321:log-group:/x",
    ));
    assert!(refused(&r).contains("account"), "{}", refused(&r));
}

#[test]
fn a_resource_arn_with_an_empty_account_is_refused() {
    let r = with_statement(stmt("Allow", "s3:GetObject", "arn:aws:s3:::bucket/key"));
    assert!(refused(&r).contains("empty account"), "{}", refused(&r));
}

#[test]
fn a_statement_effect_other_than_allow_or_deny_is_refused() {
    let r = with_statement(stmt(
        "Maybe",
        "logs:PutLogEvents",
        &format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x"),
    ));
    assert!(refused(&r).contains("Allow or Deny"));
}

#[test]
fn a_template_marker_in_an_iam_field_is_refused() {
    let mut r = role();
    r.cloud.iam.description = Some("fleet {{params.x}}".into());
    assert!(refused(&r).contains("template"));
    let mut r = role();
    r.cloud.iam.path = Some("/{{params.x}}/".into());
    assert!(refused(&r).contains("template"));
    let mut r = role();
    r.cloud.iam.tags.insert("k".into(), "{{secrets.x}}".into());
    assert!(refused(&r).contains("template"));
    let mut r = role();
    r.cloud.iam.inline_policies[0].name = "p{{params.x}}".into();
    assert!(refused(&r).contains("template"));
    let r = with_statement(stmt(
        "Allow",
        "logs:{{params.x}}",
        &format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x"),
    ));
    assert!(refused(&r).contains("template"));
}

#[test]
fn a_template_marker_in_aws_account_is_refused() {
    let mut r = role();
    r.cloud.aws.aws_account = Some("{{params.account}}".into());
    assert!(refused(&r).contains("template"));
}

#[test]
fn a_managed_target_over_several_machines_is_refused() {
    let mut r = role();
    r.machine = MachineTarget::Multiple(vec!["a".into(), "b".into()]);
    assert!(refused(&r).contains("machine"));
}

#[test]
fn state_absent_is_refused() {
    let mut r = role();
    r.state = Some("absent".into());
    assert!(refused(&r).contains("absent"));
}

#[test]
fn sudo_true_is_refused() {
    let mut r = role();
    r.sudo = true;
    assert!(refused(&r).contains("sudo"));
}

#[test]
fn a_session_of_exactly_43200_is_accepted() {
    let mut r = role();
    r.cloud.iam.max_session_duration = Some(43200);
    assert!(validate_iam_role_resource("role", &r).is_ok());
}

#[test]
fn a_question_mark_in_a_resource_arn_is_refused() {
    let r = with_statement(stmt(
        "Allow",
        "logs:PutLogEvents",
        &format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x?"),
    ));
    assert!(refused(&r).contains("wildcard"), "{}", refused(&r));
}

#[test]
fn a_template_marker_in_a_trust_entry_is_refused() {
    let mut r = role();
    r.cloud.iam.trust = vec!["{{x}}.amazonaws.com".into()];
    assert!(refused(&r).contains("template"));
}

#[test]
fn a_template_marker_in_a_resource_arn_is_refused() {
    let r = with_statement(stmt(
        "Allow",
        "logs:PutLogEvents",
        &format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/{{{{x}}}}"),
    ));
    assert!(refused(&r).contains("template"));
}

#[test]
fn a_template_marker_in_the_role_name_is_refused() {
    let mut r = role();
    r.cloud.iam.role = Some("fleet-{{x}}".into());
    assert!(refused(&r).contains("template"));
}

#[test]
fn a_template_marker_in_a_tag_key_is_refused() {
    let mut r = role();
    r.cloud.iam.tags.insert("{{x}}".into(), "v".into());
    assert!(refused(&r).contains("template"));
}
