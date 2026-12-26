//! FJ-CODEBUILD-001 §4.3: unit tests for `apply_scripts_for_read`, `ReadScript`, and `ReadMask`.

use super::{
    apply_script, apply_script_for_lint, apply_scripts_for_read, ApplyMode, ReadMask, ReadScript,
};
use crate::core::error::ForjarError;
use crate::core::types::{Resource, ResourceType};
use indexmap::IndexMap;

#[test]
fn guarded_iam_role_is_skipped_in_both_modes_for_plain_and_masked() {
    let r = Resource {
        resource_type: ResourceType::IamRole,
        ..Default::default()
    };
    let map = IndexMap::new();
    for mask in [ReadMask::Plain, ReadMask::Masked] {
        let [(m1, r1), (m2, r2)] = apply_scripts_for_read(&r, &map, mask);
        assert_eq!((m1, m2), (ApplyMode::Create, ApplyMode::Update));
        assert!(matches!(r1, ReadScript::Skipped));
        assert!(matches!(r2, ReadScript::Skipped));
    }
}

#[test]
fn secret_bearing_unguarded_resource_distinguishes_masked_and_plain() {
    let r = Resource {
        resource_type: ResourceType::File,
        path: Some("/tmp/secret.txt".into()),
        content: Some("token={{secrets.api_key}}".into()),
        ..Default::default()
    };
    let map = IndexMap::new();
    let want_masked = apply_script_for_lint(&r).expect("masked must succeed");
    let want_plain_err = apply_script(&r).expect_err("plain must refuse secret");
    let [(_, mc), (_, mu)] = apply_scripts_for_read(&r, &map, ReadMask::Masked);
    assert!(matches!(mu, ReadScript::Skipped));
    match mc {
        ReadScript::Script(s) => assert_eq!(s, want_masked),
        other => panic!("expected Script for Masked, got {other:?}"),
    }
    let [(_, pc), (_, pu)] = apply_scripts_for_read(&r, &map, ReadMask::Plain);
    assert!(matches!(pu, ReadScript::Skipped));
    match pc {
        ReadScript::Failed(e) => assert_eq!(e.into_untyped(), want_plain_err),
        other => panic!("expected Failed for Plain, got {other:?}"),
    }
}

#[test]
fn plain_file_and_non_dispatchable_recipe_match_apply_script_and_into_script() {
    let file = Resource {
        resource_type: ResourceType::File,
        path: Some("/tmp/plain.txt".into()),
        content: Some("hello".into()),
        ..Default::default()
    };
    let map = IndexMap::new();
    let want = apply_script(&file).unwrap();
    for mask in [ReadMask::Plain, ReadMask::Masked] {
        let [(_, c), (_, u)] = apply_scripts_for_read(&file, &map, mask);
        assert_eq!(c.into_script().as_deref(), Some(want.as_str()));
        assert!(matches!(u, ReadScript::Skipped) && u.into_script().is_none());
    }
    let recipe = Resource {
        resource_type: ResourceType::Recipe,
        ..Default::default()
    };
    let want_err = apply_script(&recipe).unwrap_err();
    for mask in [ReadMask::Plain, ReadMask::Masked] {
        let [(_, c), (_, u)] = apply_scripts_for_read(&recipe, &map, mask);
        assert!(matches!(u, ReadScript::Skipped));
        match c {
            ReadScript::Failed(e) => assert_eq!(e.into_untyped(), want_err),
            other => panic!("expected Failed for Recipe, got {other:?}"),
        }
    }
    assert!(ReadScript::Failed(ForjarError::other("x"))
        .into_script()
        .is_none());
}
