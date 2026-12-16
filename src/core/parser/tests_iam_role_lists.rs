//! FJ-CODEBUILD-001 row 1b: every entry of each `iam_role` list is checked at every
//! position. Each list test puts the bad entry at position 0, 1 and 2 of a three-entry
//! list (the other two are valid), so a walk that reads only the first entry or only the
//! last one fails at some position. The parse-level case pins the call site: both the
//! blanket refusal and the validator reason.

use super::iam_role_validate::validate_iam_role_resource;
use super::resource_types::validate_resource_type;
use super::tests_iam_role_validate::{refused, role, ACCOUNT};
use crate::core::types::*;

const POSITIONS: [usize; 3] = [0, 1, 2];

fn ok_arn() -> String {
    format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x")
}

/// A marked ARN: the template marker is the only thing wrong with it.
fn marked_arn() -> String {
    format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/{{{{x}}}}")
}

/// A three-entry list: `bad()` at `pos`, `good()` at the other two positions.
fn at_position<T>(pos: usize, good: impl Fn() -> T, bad: impl Fn() -> T) -> Vec<T> {
    (0..3)
        .map(|i| if i == pos { bad() } else { good() })
        .collect()
}

fn statement(effect: &str, actions: Vec<String>, resources: Vec<String>) -> IamStatement {
    IamStatement {
        effect: effect.into(),
        actions,
        resources,
    }
}

/// A valid statement: one action and one exact ARN in the declared account.
fn good_statement(arn: &str) -> IamStatement {
    statement("Allow", vec!["logs:PutLogEvents".into()], vec![arn.into()])
}

fn policy(name: &str, statements: Vec<IamStatement>) -> IamInlinePolicy {
    IamInlinePolicy {
        name: name.into(),
        statements,
    }
}

/// `role()` with its inline policies replaced.
fn with_policies(policies: Vec<IamInlinePolicy>) -> Resource {
    let mut r = role();
    r.cloud.iam.inline_policies = policies;
    r
}

/// `role()` with its single inline policy's statements replaced.
fn with_statements(statements: Vec<IamStatement>) -> Resource {
    with_policies(vec![policy("logs", statements)])
}

#[test]
fn rule_walk_checks_every_statement_position() {
    let arn = ok_arn();
    for pos in POSITIONS {
        let statements = at_position(
            pos,
            || good_statement(&arn),
            || statement("Grant", vec!["logs:PutLogEvents".into()], vec![arn.clone()]),
        );
        let m = refused(&with_statements(statements));
        assert!(
            m.contains("must be Allow or Deny"),
            "statement at position {pos}: {m}"
        );
    }
}

#[test]
fn rule_walk_checks_every_action_position() {
    let arn = ok_arn();
    for pos in POSITIONS {
        let actions = at_position(pos, || "logs:PutLogEvents".to_string(), || "*".to_string());
        let r = with_statements(vec![statement("Allow", actions, vec![arn.clone()])]);
        let m = refused(&r);
        assert!(m.contains("wildcard"), "action at position {pos}: {m}");
    }
}

#[test]
fn rule_walk_checks_every_resource_position() {
    for pos in POSITIONS {
        let resources = at_position(pos, ok_arn, || "*".to_string());
        let r = with_statements(vec![statement(
            "Allow",
            vec!["logs:PutLogEvents".into()],
            resources,
        )]);
        let m = refused(&r);
        assert!(m.contains("wildcard"), "resource at position {pos}: {m}");
    }
}

#[test]
fn rule_walk_checks_every_inline_policy_position() {
    let arn = ok_arn();
    for pos in POSITIONS {
        let policies = at_position(
            pos,
            || policy("logs", vec![good_statement(&arn)]),
            || {
                policy(
                    "open",
                    vec![statement(
                        "Allow",
                        vec!["logs:PutLogEvents".into()],
                        vec!["*".into()],
                    )],
                )
            },
        );
        let m = refused(&with_policies(policies));
        assert!(
            m.contains("wildcard"),
            "inline policy at position {pos}: {m}"
        );
    }
}

#[test]
fn rule_walk_checks_every_trust_position() {
    for pos in POSITIONS {
        let mut r = role();
        r.cloud.iam.trust = at_position(
            pos,
            || "codebuild.amazonaws.com".to_string(),
            || "ec2.example.com".to_string(),
        );
        let m = refused(&r);
        assert!(
            m.contains("service principal"),
            "trust entry at position {pos}: {m}"
        );
    }
}

#[test]
fn template_scan_checks_every_statement_position() {
    let arn = ok_arn();
    for pos in POSITIONS {
        let statements = at_position(
            pos,
            || good_statement(&arn),
            || {
                statement(
                    "Allow{{x}}",
                    vec!["logs:PutLogEvents".into()],
                    vec![arn.clone()],
                )
            },
        );
        let m = refused(&with_statements(statements));
        assert!(m.contains("template"), "statement at position {pos}: {m}");
    }
}

#[test]
fn template_scan_checks_every_action_position() {
    let arn = ok_arn();
    for pos in POSITIONS {
        let actions = at_position(
            pos,
            || "logs:PutLogEvents".to_string(),
            || "logs:{{x}}".to_string(),
        );
        let r = with_statements(vec![statement("Allow", actions, vec![arn.clone()])]);
        let m = refused(&r);
        assert!(m.contains("template"), "action at position {pos}: {m}");
    }
}

#[test]
fn template_scan_checks_every_resource_position() {
    let arn = ok_arn();
    let marked = marked_arn();
    for pos in POSITIONS {
        let resources = at_position(pos, || arn.clone(), || marked.clone());
        let r = with_statements(vec![statement(
            "Allow",
            vec!["logs:PutLogEvents".into()],
            resources,
        )]);
        let m = refused(&r);
        assert!(m.contains("template"), "resource at position {pos}: {m}");
    }
}

#[test]
fn template_scan_checks_every_inline_policy_name_position() {
    let arn = ok_arn();
    for pos in POSITIONS {
        let policies = at_position(
            pos,
            || policy("logs", vec![good_statement(&arn)]),
            || policy("p{{x}}", vec![good_statement(&arn)]),
        );
        let m = refused(&with_policies(policies));
        assert!(
            m.contains("template"),
            "inline policy name at position {pos}: {m}"
        );
    }
}

#[test]
fn template_scan_checks_every_trust_position() {
    for pos in POSITIONS {
        let mut r = role();
        r.cloud.iam.trust = at_position(
            pos,
            || "codebuild.amazonaws.com".to_string(),
            || "{{x}}.amazonaws.com".to_string(),
        );
        let m = refused(&r);
        assert!(m.contains("template"), "trust entry at position {pos}: {m}");
    }
}

#[test]
fn template_scan_checks_every_tag_position() {
    // The keys sort as a, m, z, so position N is the N-th key in sorted order.
    for pos in POSITIONS {
        let mut r = role();
        for (i, key) in ["a", "m", "z"].iter().enumerate() {
            let value = if i == pos { "{{x}}" } else { "v" };
            r.cloud.iam.tags.insert(key.to_string(), value.to_string());
        }
        let m = refused(&r);
        assert!(m.contains("template"), "tag at sorted position {pos}: {m}");
    }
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
        statement("Allow", vec!["logs:PutLogEvents".into()], vec![arn.clone()]),
        statement(
            "Deny",
            vec!["logs:DeleteLogStream".into()],
            vec![arn.clone()],
        ),
    ]);
    r.cloud.iam.trust = vec!["codebuild.amazonaws.com".into(), "ec2.amazonaws.com".into()];
    r.cloud.iam.tags.insert("a".into(), "v".into());
    r.cloud.iam.tags.insert("b".into(), "w".into());
    assert!(validate_iam_role_resource("role", &r).is_ok());
}

#[test]
fn a_second_statement_with_a_wildcard_resource_is_refused() {
    let arn = ok_arn();
    let r = with_statements(vec![
        good_statement(&arn),
        statement("Allow", vec!["logs:PutLogEvents".into()], vec!["*".into()]),
    ]);
    assert!(refused(&r).contains("wildcard"), "{}", refused(&r));
}

#[test]
fn a_template_marker_in_a_second_statement_is_refused() {
    let arn = ok_arn();
    let r = with_statements(vec![
        good_statement(&arn),
        statement("Allow", vec!["logs:{{params.x}}".into()], vec![arn.clone()]),
    ]);
    assert!(refused(&r).contains("template"), "{}", refused(&r));
}
