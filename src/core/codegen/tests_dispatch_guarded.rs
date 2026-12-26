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

/// FJ-CODEBUILD-001 section 4.3, the destroy direction. `destroy_single_resource`
/// (`src/cli/destroy.rs` L18-20) sets `state` to "absent" and then calls
/// `apply_script`, so a guarded type reaches the guard with `state: absent`.
/// The refusal must be the guarded-type reason, not `NOT_DISPATCHABLE`, and it
/// must not depend on `state`: the absent echo of `dispatch.rs` covers only
/// Task, Build and WasmBundle.
#[test]
fn apply_script_refuses_a_guarded_type_declared_absent_with_the_guard_reason() {
    for resource_type in ResourceType::ALL.iter().filter(|t| is_guarded(t)) {
        for state in [None, Some("present"), Some("absent")] {
            let resource = Resource {
                resource_type: resource_type.clone(),
                state: state.map(str::to_string),
                ..Default::default()
            };
            let err = apply_script(&resource)
                .expect_err("a guarded type must not produce an apply script, in any state");
            assert_eq!(
                err, GUARDED_APPLY_REFUSAL,
                "{resource_type} state {state:?}"
            );
        }
    }
}

#[test]
fn apply_script_inner_table_and_pending_consistency() {
    use super::dispatch::{handlers, in_declared_privilege_context, NOT_DISPATCHABLE};
    use super::dispatch_guarded::{
        apply_script_inner, apply_script_mode, guarded_apply, pending_guarded_modes, ApplyMode,
    };
    let stub = |r: &Resource, m: ApplyMode| -> Option<String> {
        if r.resource_type == ResourceType::IamRole && m != ApplyMode::Unguarded {
            return Some(format!("stub:{m:?}"));
        }
        handlers(&r.resource_type).map(|h| (h.apply)(r))
    };
    let iam = resource_of(ResourceType::IamRole);
    let u = apply_script_inner(&iam, ApplyMode::Unguarded, stub).unwrap_err();
    assert_eq!(u.into_untyped(), GUARDED_APPLY_REFUSAL);
    let c = apply_script_inner(&iam, ApplyMode::Create, stub).unwrap();
    assert_eq!(c, "stub:Create");
    let mut sec = resource_of(ResourceType::IamRole);
    sec.name = Some("{{secrets.role}}".into());
    let s = apply_script_inner(&sec, ApplyMode::Create, stub).unwrap_err();
    assert!(s.into_untyped().contains("unresolved secret"));
    let f = resource_of(ResourceType::File);
    let exp = in_declared_privilege_context(&f, (handlers(&ResourceType::File).unwrap().apply)(&f));
    for m in [ApplyMode::Unguarded, ApplyMode::Create, ApplyMode::Update] {
        assert_eq!(apply_script_mode(&f, m).unwrap(), exp);
    }
    let r = apply_script_mode(&resource_of(ResourceType::Recipe), ApplyMode::Unguarded);
    assert_eq!(r.unwrap_err().into_untyped(), NOT_DISPATCHABLE);
    let pending = pending_guarded_modes();
    for t in ResourceType::ALL.iter().filter(|t| is_guarded(t)) {
        for m in [ApplyMode::Create, ApplyMode::Update] {
            let pair = (t.clone(), m);
            assert_eq!(pending.contains(&pair), guarded_apply(t, m).is_none());
        }
    }
}
