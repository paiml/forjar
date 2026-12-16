//! FJ-CODEBUILD-001 row 1b: the action and resource checks of every statement, at statement
//! positions 0, 1 and 2 of one policy and of a later inline policy. Each test puts one bad
//! statement at one position and two valid statements at the others, so only the bad one
//! can cause the refusal.

use super::tests_iam_role_validate::{refused, role, ACCOUNT};
use crate::core::types::*;

const POSITIONS: [usize; 3] = [0, 1, 2];

fn ok_arn() -> String {
    format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x")
}

fn marked_arn() -> String {
    format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/{{{{x}}}}")
}

fn statement(actions: &[&str], resources: &[&str]) -> IamStatement {
    IamStatement {
        effect: "Allow".into(),
        actions: actions.iter().map(|s| s.to_string()).collect(),
        resources: resources.iter().map(|s| s.to_string()).collect(),
    }
}

/// A valid statement: one action and one exact ARN in the declared account.
fn good() -> IamStatement {
    statement(&["logs:PutLogEvents"], &[ok_arn().as_str()])
}

fn bad_action() -> IamStatement {
    statement(&["*"], &[ok_arn().as_str()])
}

fn bad_resource() -> IamStatement {
    statement(&["logs:PutLogEvents"], &["*"])
}

fn marked_action() -> IamStatement {
    statement(&["logs:{{x}}"], &[ok_arn().as_str()])
}

fn marked_resource() -> IamStatement {
    statement(&["logs:PutLogEvents"], &[marked_arn().as_str()])
}

/// `role()` whose single inline policy holds `statements`.
fn one_policy(statements: Vec<IamStatement>) -> Resource {
    let mut r = role();
    r.cloud.iam.inline_policies[0].statements = statements;
    r
}

/// `role()` plus a second inline policy, `second`, that holds `statements`.
fn second_policy(statements: Vec<IamStatement>) -> Resource {
    let mut r = role();
    r.cloud.iam.inline_policies.push(IamInlinePolicy {
        name: "second".into(),
        statements,
    });
    r
}

/// Three statements: `bad()` at `pos`, `good()` at the other two.
fn statements_with_bad_at(pos: usize, bad: impl Fn() -> IamStatement) -> Vec<IamStatement> {
    (0..3)
        .map(|i| if i == pos { bad() } else { good() })
        .collect()
}

/// Each position in turn: the refusal must name `expect`, and the message names the position.
fn assert_refused_at_each_position(
    build: impl Fn(Vec<IamStatement>) -> Resource,
    bad: impl Fn() -> IamStatement,
    expect: &str,
) {
    for pos in POSITIONS {
        let m = refused(&build(statements_with_bad_at(pos, &bad)));
        assert!(m.contains(expect), "bad statement at position {pos}: {m}");
    }
}

#[test]
fn rule_walk_refuses_a_wildcard_action_at_every_statement_position() {
    assert_refused_at_each_position(one_policy, bad_action, "wildcard");
}

#[test]
fn rule_walk_refuses_a_wildcard_resource_at_every_statement_position() {
    assert_refused_at_each_position(one_policy, bad_resource, "wildcard");
}

#[test]
fn template_scan_refuses_a_marker_in_an_action_at_every_statement_position() {
    assert_refused_at_each_position(one_policy, marked_action, "template");
}

#[test]
fn template_scan_refuses_a_marker_in_a_resource_at_every_statement_position() {
    assert_refused_at_each_position(one_policy, marked_resource, "template");
}

#[test]
fn rule_walk_refuses_a_wildcard_in_a_later_inline_policy_at_every_statement_position() {
    assert_refused_at_each_position(second_policy, bad_action, "wildcard");
    assert_refused_at_each_position(second_policy, bad_resource, "wildcard");
}

#[test]
fn template_scan_refuses_a_marker_in_a_later_inline_policy_at_every_statement_position() {
    assert_refused_at_each_position(second_policy, marked_action, "template");
    assert_refused_at_each_position(second_policy, marked_resource, "template");
}
