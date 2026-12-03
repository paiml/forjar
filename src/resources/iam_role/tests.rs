//! W05a: `spec_of` refuses every bad `iam_role` declaration and accepts a good one.

use super::spec_of;
use crate::core::types::{IamInlinePolicy, IamSpec, IamStatement, Resource, ResourceType};

fn good() -> Resource {
    let stmt = IamStatement {
        effect: "Allow".into(),
        actions: vec!["sqs:ReceiveMessage".into()],
        resources: vec!["arn:aws:sqs:us-east-1:123456789012:jobs".into()],
    };
    let iam = IamSpec {
        role: Some("jobs-runner".into()),
        path: Some("/service/".into()),
        description: Some("Runs the jobs".into()),
        trust: vec!["lambda.amazonaws.com".into()],
        inline_policies: vec![IamInlinePolicy {
            name: "read-jobs".into(),
            statements: vec![stmt],
        }],
        managed_policy_arns: vec![
            "arn:aws:iam::aws:policy/service-role/AWSLambdaBasicExecutionRole".into(),
        ],
        max_session_duration: Some(3600),
        tags: [("team".to_string(), "infra".to_string())].into(),
        ..Default::default()
    };
    Resource {
        resource_type: ResourceType::IamRole,
        iam,
        ..Default::default()
    }
}

/// Mutate the good declaration and return the refusal message.
fn refused(mutate: impl FnOnce(&mut Resource)) -> String {
    let mut r = good();
    mutate(&mut r);
    spec_of(&r).expect_err("declaration should be refused")
}

fn stmt(r: &mut Resource) -> &mut IamStatement {
    &mut r.iam.inline_policies[0].statements[0]
}

#[test]
fn good_declaration_is_accepted() {
    assert!(spec_of(&good()).is_ok());
    let mut r = good();
    r.iam.role = Some("r".repeat(64));
    r.state = Some("absent".into());
    assert!(spec_of(&r).is_ok());
}

#[test]
fn role_name_charset_and_length_are_enforced() {
    assert!(refused(|r| r.iam.role = None).contains("requires `iam_role`"));
    for bad in ["a b", "x\"; rm", &"r".repeat(65)] {
        assert!(refused(|r| r.iam.role = Some(bad.into())).contains("not a valid role name"));
    }
}

#[test]
fn trust_must_be_service_principals() {
    assert!(refused(|r| r.iam.trust.clear()).contains("requires `iam_trust`"));
    for bad in ["*", "arn:aws:iam::1:root"] {
        assert!(refused(|r| r.iam.trust = vec![bad.into()]).contains("<service>.amazonaws.com"));
    }
}

#[test]
fn wildcards_are_never_accepted() {
    let cases: [fn(&mut Resource); 4] = [
        |r| stmt(r).actions = vec!["sqs:*".into()],
        |r| stmt(r).resources = vec!["*".into()],
        |r| stmt(r).resources = vec!["arn:aws:sqs:*:123456789012:jobs".into()],
        |r| r.iam.managed_policy_arns = vec!["arn:aws:iam::aws:policy/*".into()],
    ];
    for mutate in cases {
        assert!(refused(mutate).contains("wildcards are refused"));
    }
}

#[test]
fn action_resource_and_managed_arn_shapes_are_checked() {
    assert!(
        refused(|r| stmt(r).actions = vec!["SQS:Receive".into()]).contains("not service:Action")
    );
    assert!(refused(|r| stmt(r).resources = vec!["jobs".into()]).contains("not an arn:aws ARN"));
    assert!(
        refused(|r| stmt(r).resources = vec!["arn:aws:sqs:us-east-1:12345:jobs".into()])
            .contains("arn:aws")
    );
    assert!(
        refused(|r| r.iam.managed_policy_arns = vec!["arn:aws:s3:::bucket".into()])
            .contains("iam policy ARN")
    );
}

#[test]
fn effect_and_policy_shape_are_checked() {
    assert!(refused(|r| stmt(r).effect = "Maybe".into()).contains("Allow or Deny"));
    assert!(refused(|r| r.iam.inline_policies[0].statements.clear()).contains("no statements"));
    assert!(refused(|r| r.iam.inline_policies[0].name = "bad name".into()).contains("policy name"));
}

#[test]
fn path_description_duration_tags_and_state_are_bounded() {
    assert!(refused(|r| r.iam.path = Some("service".into())).contains("iam_path"));
    assert!(refused(|r| r.iam.description = Some("é".into())).contains("printable ASCII"));
    assert!(refused(|r| r.iam.max_session_duration = Some(43_201)).contains("3600..=43200"));
    assert!(refused(|r| {
        r.iam.tags.insert("k".into(), "v".repeat(257));
    })
    .contains("tag `k`"));
    assert!(refused(|r| r.state = Some("latest".into())).contains("present or absent"));
}
