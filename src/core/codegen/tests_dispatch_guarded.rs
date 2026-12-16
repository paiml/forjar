//! Tests: FJ-CODEBUILD-001 section 4.3, the guarded-type predicate and the
//! refusal that `apply_script` gives a guarded type.

use super::apply_script;
use super::dispatch_guarded::{is_guarded, GUARDED_APPLY_REFUSAL};
use crate::core::types::{Resource, ResourceType};

fn resource_of(resource_type: ResourceType) -> Resource {
    Resource {
        resource_type,
        ..Default::default()
    }
}

#[test]
fn is_guarded_holds_for_exactly_iam_role_over_every_type() {
    for resource_type in ResourceType::ALL.iter() {
        let expected = matches!(resource_type, ResourceType::IamRole);
        assert_eq!(is_guarded(resource_type), expected, "{resource_type}");
    }
}

#[test]
fn apply_script_refuses_a_guarded_type_with_the_guard_reason() {
    let err = apply_script(&resource_of(ResourceType::IamRole))
        .expect_err("a guarded type must not produce an apply script");
    assert_eq!(err, GUARDED_APPLY_REFUSAL);
}

#[test]
fn apply_script_never_gives_the_guard_reason_to_an_unguarded_type() {
    for resource_type in ResourceType::ALL.iter().filter(|t| !is_guarded(t)) {
        let result = apply_script(&resource_of(resource_type.clone()));
        assert_ne!(
            result.err().as_deref(),
            Some(GUARDED_APPLY_REFUSAL),
            "{resource_type} is not guarded"
        );
    }
}
