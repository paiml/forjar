//! FJ-CODEBUILD-001 row 1b: every entry of each `iam_role` list is checked, not only
//! the first. Each list gets a rule fixture (a bad second entry is refused by its own
//! rule) and, where the template scan also walks the list, a template fixture. The
//! parse-level case pins the call site: both the blanket refusal and the validator reason.

use super::iam_role_validate::validate_iam_role_resource;
use super::resource_types::validate_resource_type;
use super::tests_iam_role_validate::{refused, role, ACCOUNT};
use crate::core::types::*;

fn ok_arn() -> String {
    format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x")
}

fn statement(effect: &str, actions: &[&str], resources: &[&str]) -> IamStatement {
    IamStatement {
        effect: effect.into(),
        actions: actions.iter().map(|s| s.to_string()).collect(),
        resources: resources.iter().map(|s| s.to_string()).collect(),
    }
}

/// `role()` with its single inline policy's statements replaced.
fn with_statements(statements: Vec<IamStatement>) -> Resource {
    let mut r = role();
    r.cloud.iam.inline_policies[0].statements = statements;
    r
}

/// A second inline policy named `name`, holding `statements`, appended to `role()`.
fn with_second_policy(name: &str, statements: Vec<IamStatement>) -> Resource {
    let mut r = role();
    r.cloud.iam.inline_policies.push(IamInlinePolicy {
        name: name.into(),
        statements,
    });
    r
}

#[test]
fn a_second_statement_with_a_wildcard_resource_is_refused() {
    let arn = ok_arn();
    let r = with_statements(vec![
        statement("Allow", &["logs:PutLogEvents"], &[arn.as_str()]),
        statement("Allow", &["logs:PutLogEvents"], &["*"]),
    ]);
    assert!(refused(&r).contains("wildcard"), "{}", refused(&r));
}

#[test]
fn a_template_marker_in_a_second_statement_is_refused() {
    let arn = ok_arn();
    let r = with_statements(vec![
        statement("Allow", &["logs:PutLogEvents"], &[arn.as_str()]),
        statement("Allow", &["logs:{{params.x}}"], &[arn.as_str()]),
    ]);
    assert!(refused(&r).contains("template"), "{}", refused(&r));
}

#[test]
fn a_second_action_with_a_wildcard_is_refused() {
    let arn = ok_arn();
    let r = with_statements(vec![statement(
        "Allow",
        &["logs:PutLogEvents", "*"],
        &[arn.as_str()],
    )]);
    assert!(refused(&r).contains("wildcard"), "{}", refused(&r));
}

#[test]
fn a_template_marker_in_a_second_action_is_refused() {
    let arn = ok_arn();
    let r = with_statements(vec![statement(
        "Allow",
        &["logs:PutLogEvents", "logs:{{params.x}}"],
        &[arn.as_str()],
    )]);
    assert!(refused(&r).contains("template"), "{}", refused(&r));
}

#[test]
fn a_second_resource_with_a_wildcard_is_refused() {
    let arn = ok_arn();
    let r = with_statements(vec![statement(
        "Allow",
        &["logs:PutLogEvents"],
        &[arn.as_str(), "*"],
    )]);
    assert!(refused(&r).contains("wildcard"), "{}", refused(&r));
}

#[test]
fn a_template_marker_in_a_second_resource_is_refused() {
    let arn = ok_arn();
    let marked = format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/{{{{x}}}}");
    let r = with_statements(vec![statement(
        "Allow",
        &["logs:PutLogEvents"],
        &[arn.as_str(), marked.as_str()],
    )]);
    assert!(refused(&r).contains("template"), "{}", refused(&r));
}

#[test]
fn a_second_inline_policy_with_a_wildcard_is_refused() {
    let r = with_second_policy(
        "second",
        vec![statement("Allow", &["logs:PutLogEvents"], &["*"])],
    );
    assert!(refused(&r).contains("wildcard"), "{}", refused(&r));
}

#[test]
fn a_template_marker_in_a_second_inline_policy_name_is_refused() {
    let arn = ok_arn();
    let r = with_second_policy(
        "p{{params.x}}",
        vec![statement("Allow", &["logs:PutLogEvents"], &[arn.as_str()])],
    );
    assert!(refused(&r).contains("template"), "{}", refused(&r));
}

#[test]
fn a_second_trust_entry_that_is_not_a_service_principal_is_refused() {
    let mut r = role();
    r.cloud.iam.trust = vec!["codebuild.amazonaws.com".into(), "ec2.example.com".into()];
    assert!(refused(&r).contains("service principal"), "{}", refused(&r));
}

#[test]
fn a_template_marker_in_a_second_trust_entry_is_refused() {
    let mut r = role();
    r.cloud.iam.trust = vec![
        "codebuild.amazonaws.com".into(),
        "{{x}}.amazonaws.com".into(),
    ];
    assert!(refused(&r).contains("template"), "{}", refused(&r));
}

#[test]
fn a_template_marker_in_a_second_tag_is_refused() {
    let mut r = role();
    r.cloud.iam.tags.insert("a".into(), "v".into());
    r.cloud.iam.tags.insert("z".into(), "{{x}}".into());
    assert!(refused(&r).contains("template"), "{}", refused(&r));
}

#[test]
fn a_parse_of_an_invalid_iam_role_reports_the_blanket_refusal_and_the_validator_reason() {
    let mut r = role();
    r.cloud.iam.path = Some("service/".into());
    let mut e = Vec::new();
    validate_resource_type("role", &r, &mut e);
    let m: Vec<String> = e.into_iter().map(|x| x.message).collect();
    assert_eq!(m.len(), 2, "{m:?}");
    assert!(
        m.iter()
            .any(|x| x == "resource 'role' (iam_role): not yet validated (W05a part 2)"),
        "{m:?}"
    );
    assert!(
        m.iter()
            .any(|x| x.contains("iam_path 'service/' must be / or /segment/")),
        "{m:?}"
    );
}

#[test]
fn the_validator_still_accepts_a_role_whose_lists_are_all_good() {
    let arn = ok_arn();
    let mut r = with_statements(vec![
        statement("Allow", &["logs:PutLogEvents"], &[arn.as_str()]),
        statement("Deny", &["logs:DeleteLogStream"], &[arn.as_str()]),
    ]);
    r.cloud.iam.trust = vec!["codebuild.amazonaws.com".into(), "ec2.amazonaws.com".into()];
    r.cloud.iam.tags.insert("a".into(), "v".into());
    r.cloud.iam.tags.insert("b".into(), "w".into());
    assert!(validate_iam_role_resource("role", &r).is_ok());
}
