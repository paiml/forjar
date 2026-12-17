//! Leading `..` on a relative path must survive normalization: `../x` is not `x`.
#![allow(clippy::unwrap_used)]

use crate::core::parser::parse_config;
use crate::core::prove::{normalize_path, prove, Assurance};

/// I3 state and detail for a single-machine config with the given resources.
fn i3(resources: &str) -> (Assurance, String) {
    let yaml = format!(
        "version: \"1.0\"\nname: t\nmachines:\n  m1:\n    hostname: m1\n    addr: 1.2.3.4\nresources:\n{resources}"
    );
    let cfg = parse_config(&yaml).unwrap_or_else(|e| panic!("parse failed: {e}\n---\n{yaml}"));
    let report = prove(&cfg, "test.yaml");
    let inv = report.invariants.iter().find(|i| i.id == "I3").unwrap();
    (inv.state, inv.detail.clone())
}

#[test]
fn dotdot_path_and_bare_name_do_not_collide() {
    let (state, detail) = i3(
        "  a: { type: file, machine: m1, path: \"../x\", content: x }\n  b: { type: file, machine: m1, path: x, content: y }\n",
    );
    assert_ne!(state, Assurance::Falsified, "false I3 collision: {detail}");
}

#[test]
fn two_resources_on_the_same_dotdot_path_still_collide() {
    let (state, detail) = i3(
        "  a: { type: file, machine: m1, path: \"../x\", content: x }\n  b: { type: file, machine: m1, path: \"../x\", content: y }\n",
    );
    assert_eq!(state, Assurance::Falsified, "detail: {detail}");
}

#[test]
fn leading_dotdot_is_kept_on_relative_paths() {
    assert_eq!(normalize_path("../x"), "../x");
    assert_eq!(normalize_path("../../x"), "../../x");
    assert_eq!(normalize_path("./../x"), "../x");
}

#[test]
fn inner_dotdot_still_cancels_the_segment_before_it() {
    assert_eq!(normalize_path("a/../../x"), "../x");
}

#[test]
fn absolute_paths_still_drop_dotdot_above_root() {
    assert_eq!(normalize_path("/a/b/../c"), "/a/c");
    assert_eq!(normalize_path("/../x"), "/x");
}
