//! Tests for FJ-2711 change propagation across `depends_on` (`propagation.rs`).

use super::propagation::propagate_changes;
use crate::core::types::*;

fn config(yaml_resources: &str) -> ForjarConfig {
    let yaml = format!(
        "\nversion: \"1.0\"\nname: test\nmachines:\n  m1:\n    hostname: m1\n    addr: 127.0.0.1\nresources:\n{yaml_resources}"
    );
    serde_yaml_ng::from_str(&yaml).unwrap()
}

fn change(id: &str, action: PlanAction) -> PlannedChange {
    PlannedChange {
        resource_id: id.to_string(),
        machine: "m1".to_string(),
        resource_type: ResourceType::File,
        action,
        description: format!("{id}: noop"),
    }
}

fn order(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

#[test]
fn propagate_promotes_noop_dependent() {
    let cfg = config(
        "  a:\n    type: file\n    machine: m1\n    path: /tmp/a\n    content: \"a\"\n  b:\n    type: file\n    machine: m1\n    path: /tmp/b\n    content: \"b\"\n    depends_on: [a]\n",
    );
    let mut changes = vec![
        change("a", PlanAction::Update),
        change("b", PlanAction::NoOp),
    ];
    let promoted = propagate_changes(&cfg, &order(&["a", "b"]), &mut changes);
    assert_eq!(promoted, 1);
    assert_eq!(changes[1].action, PlanAction::Update);
    assert_eq!(changes[1].description, "b: rebuild — dependency a changed");
}

#[test]
fn propagate_chain_reaches_fixpoint() {
    let cfg = config(
        "  a:\n    type: file\n    machine: m1\n    path: /tmp/a\n    content: \"a\"\n  b:\n    type: file\n    machine: m1\n    path: /tmp/b\n    content: \"b\"\n    depends_on: [a]\n  c:\n    type: file\n    machine: m1\n    path: /tmp/c\n    content: \"c\"\n    depends_on: [b]\n",
    );
    let mut changes = vec![
        change("a", PlanAction::Update),
        change("b", PlanAction::NoOp),
        change("c", PlanAction::NoOp),
    ];
    let promoted = propagate_changes(&cfg, &order(&["a", "b", "c"]), &mut changes);
    assert_eq!(promoted, 2);
    assert_eq!(changes[1].action, PlanAction::Update);
    assert_eq!(changes[2].action, PlanAction::Update);
}

#[test]
fn propagate_leaves_unrelated_noop() {
    let cfg = config(
        "  a:\n    type: file\n    machine: m1\n    path: /tmp/a\n    content: \"a\"\n  c:\n    type: file\n    machine: m1\n    path: /tmp/c\n    content: \"c\"\n",
    );
    let mut changes = vec![change("a", PlanAction::NoOp), change("c", PlanAction::NoOp)];
    let promoted = propagate_changes(&cfg, &order(&["a", "c"]), &mut changes);
    assert_eq!(promoted, 0);
    assert_eq!(changes[1].action, PlanAction::NoOp);
}
