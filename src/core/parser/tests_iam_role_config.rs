//! FJ-CODEBUILD-001 row 1b: config-level `iam_role` fixtures. Each refusal is
//! pinned at the first, middle and last position of the list it walks.

use super::iam_role_validate::validate_iam_role_config;
use super::parse_config;
use super::tests_iam_role_validate::{refused, role, stmt, ACCOUNT};
use crate::core::types::*;

const OTHER_ACCOUNT: &str = "210987654321";

/// A machines-only config: `localhost` is the control node.
fn machines_yaml(addr: &str, transport: Option<&str>) -> String {
    let t = transport
        .map(|t| format!("    transport: {t}\n"))
        .unwrap_or_default();
    format!(
        "version: '1.0'\nname: t\nmachines:\n  localhost:\n    hostname: localhost\n    addr: {addr}\n{t}"
    )
}

fn config_with(machines: &str, resources: Vec<(&str, Resource)>) -> ForjarConfig {
    let mut cfg = parse_config(machines).expect("machines parse");
    for (id, r) in resources {
        cfg.resources.insert(id.into(), r);
    }
    cfg
}

/// A valid `iam_role` named `name` in `account`.
fn named(name: &str, account: &str) -> Resource {
    let mut r = role();
    r.cloud.iam.role = Some(name.into());
    r.cloud.aws.aws_account = Some(account.into());
    r
}

fn refusals(cfg: &ForjarConfig) -> Vec<String> {
    let mut e = Vec::new();
    validate_iam_role_config(cfg, &mut e);
    e.into_iter().map(|x| x.message).collect()
}

fn control_node() -> String {
    machines_yaml("127.0.0.1", None)
}

#[test]
fn a_duplicate_role_at_first_and_last_position_is_refused() {
    let cfg = config_with(
        &control_node(),
        vec![
            ("a", named("dup", ACCOUNT)),
            ("b", named("other", ACCOUNT)),
            ("c", named("dup", ACCOUNT)),
        ],
    );
    let m = refusals(&cfg);
    assert!(
        m.iter().any(|x| x.contains("'dup'") && x.contains("twice")),
        "{m:?}"
    );
}

#[test]
fn a_duplicate_role_at_first_and_middle_position_is_refused() {
    let cfg = config_with(
        &control_node(),
        vec![
            ("a", named("dup", ACCOUNT)),
            ("b", named("dup", ACCOUNT)),
            ("c", named("other", ACCOUNT)),
        ],
    );
    let m = refusals(&cfg);
    assert!(
        m.iter().any(|x| x.contains("'dup'") && x.contains("twice")),
        "{m:?}"
    );
}

#[test]
fn a_duplicate_role_at_middle_and_last_position_is_refused() {
    let cfg = config_with(
        &control_node(),
        vec![
            ("a", named("other", ACCOUNT)),
            ("b", named("dup", ACCOUNT)),
            ("c", named("dup", ACCOUNT)),
        ],
    );
    let m = refusals(&cfg);
    assert!(
        m.iter().any(|x| x.contains("'dup'") && x.contains("twice")),
        "{m:?}"
    );
}

#[test]
fn one_role_name_in_two_accounts_is_accepted() {
    let cfg = config_with(
        &control_node(),
        vec![
            ("a", named("dup", ACCOUNT)),
            ("b", named("dup", OTHER_ACCOUNT)),
        ],
    );
    assert!(refusals(&cfg).is_empty(), "{:?}", refusals(&cfg));
}

#[test]
fn distinct_role_names_are_accepted() {
    let cfg = config_with(
        &control_node(),
        vec![
            ("a", named("one", ACCOUNT)),
            ("b", named("two", ACCOUNT)),
            ("c", named("three", ACCOUNT)),
        ],
    );
    assert!(refusals(&cfg).is_empty(), "{:?}", refusals(&cfg));
}

#[test]
fn a_role_on_localhost_at_127_0_0_1_is_accepted() {
    let cfg = config_with(&control_node(), vec![("a", named("one", ACCOUNT))]);
    assert!(refusals(&cfg).is_empty(), "{:?}", refusals(&cfg));
}

#[test]
fn a_role_on_a_machine_that_is_not_localhost_is_refused() {
    let mut r = named("one", ACCOUNT);
    r.machine = MachineTarget::Single("box".into());
    let cfg = config_with(&control_node(), vec![("a", r)]);
    let m = refusals(&cfg);
    assert!(m.iter().any(|x| x.contains("control node")), "{m:?}");
}

#[test]
fn a_role_on_a_localhost_that_is_not_127_0_0_1_is_refused() {
    let cfg = config_with(
        &machines_yaml("10.0.0.5", None),
        vec![("a", named("one", ACCOUNT))],
    );
    let m = refusals(&cfg);
    assert!(m.iter().any(|x| x.contains("control node")), "{m:?}");
}

#[test]
fn a_role_on_a_container_or_pepita_transport_is_refused() {
    for transport in ["container", "pepita"] {
        let cfg = config_with(
            &machines_yaml("127.0.0.1", Some(transport)),
            vec![("a", named("one", ACCOUNT))],
        );
        let m = refusals(&cfg);
        assert!(
            m.iter().any(|x| x.contains("control node")),
            "{transport}: {m:?}"
        );
    }
}

#[test]
fn an_empty_name_is_refused_at_every_inline_policy_position() {
    for empty_at in 0..3 {
        let mut r = role();
        r.cloud.iam.inline_policies = (0..3)
            .map(|i| IamInlinePolicy {
                name: if i == empty_at { "" } else { "logs" }.into(),
                statements: vec![stmt(
                    "Allow",
                    "logs:PutLogEvents",
                    &format!("arn:aws:logs:us-east-1:{ACCOUNT}:log-group:/x"),
                )],
            })
            .collect();
        let m = refused(&r);
        assert!(m.contains("must be named"), "position {empty_at}: {m}");
    }
}

#[test]
fn a_template_marker_in_a_tag_key_is_refused_at_every_position() {
    let keyed = |keys: [&str; 3]| {
        let mut r = role();
        for k in keys {
            r.cloud.iam.tags.insert(k.into(), "v".into());
        }
        r
    };
    for keys in [
        ["a{{x}}", "m", "z"],
        ["a", "m{{x}}", "z"],
        ["a", "m", "z{{x}}"],
    ] {
        let m = refused(&keyed(keys));
        assert!(m.contains("template"), "{keys:?}: {m}");
    }
}

/// One role off the control node among three iam_role resources: the refusal
/// names that resource at every position of the list.
#[test]
fn a_role_off_the_control_node_is_refused_at_every_resource_position() {
    let ids = ["a", "b", "c"];
    for off_at in 0..3 {
        let resources: Vec<(&str, Resource)> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let mut r = named(&format!("role{i}"), ACCOUNT);
                if i == off_at {
                    r.machine = MachineTarget::Single("box".into());
                }
                (*id, r)
            })
            .collect();
        let m = refusals(&config_with(&control_node(), resources));
        let want = format!(
            "resource '{}' (iam_role): machine 'box' is not the control node",
            ids[off_at]
        );
        assert_eq!(m.len(), 1, "position {off_at}: {m:?}");
        assert!(m[0].starts_with(&want), "position {off_at}: {m:?}");
    }
}

/// One machine off the control node among three machines of one iam_role
/// resource: the refusal names that machine at every position of the list.
#[test]
fn a_machine_off_the_control_node_is_refused_at_every_machine_position() {
    for off_at in 0..3 {
        let machines: Vec<String> = (0..3)
            .map(|i| if i == off_at { "box" } else { "localhost" }.to_string())
            .collect();
        let mut r = named("one", ACCOUNT);
        r.machine = MachineTarget::Multiple(machines);
        let m = refusals(&config_with(&control_node(), vec![("a", r)]));
        assert_eq!(m.len(), 1, "position {off_at}: {m:?}");
        assert!(
            m[0].starts_with("resource 'a' (iam_role): machine 'box' is not the control node"),
            "position {off_at}: {m:?}"
        );
    }
}
