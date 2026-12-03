//! #1470: a policy rule naming a field the evaluator never reads is a
//! validation error, not a rule that silently never fires.

use super::*;

fn errors_for(policies: &str) -> Vec<String> {
    let yaml = format!(
        "version: \"1.0\"\nname: t\nmachines:\n  m1:\n    hostname: m1\n    addr: 1.2.3.4\nresources: {{}}\npolicies:\n{policies}"
    );
    let config = parse_config(&yaml).unwrap();
    validate_config(&config)
        .into_iter()
        .map(|e| e.message)
        .collect()
}

#[test]
fn validate_rejects_unknown_policy_condition_field() {
    let msgs = errors_for(
        "  - type: deny\n    id: p1\n    message: no root owner\n    condition_field: onwer\n    condition_value: root\n",
    );
    assert!(
        msgs.iter().any(|m| m.contains("onwer")),
        "expected an error naming onwer, got {msgs:?}"
    );
}

#[test]
fn validate_rejects_unknown_require_field() {
    let msgs =
        errors_for("  - type: require\n    id: p2\n    message: need owner\n    field: ownr\n");
    assert!(msgs.iter().any(|m| m.contains("ownr")), "got {msgs:?}");
}

#[test]
fn validate_rejects_unknown_limit_field() {
    let msgs = errors_for(
        "  - type: limit\n    id: p3\n    message: cap tags\n    field: tagz\n    max_count: 3\n",
    );
    assert!(msgs.iter().any(|m| m.contains("tagz")), "got {msgs:?}");
}

#[test]
fn validate_accepts_known_policy_fields() {
    let msgs = errors_for(
        "  - type: deny\n    id: ok1\n    message: m\n    condition_field: owner\n    condition_value: root\n  - type: require\n    id: ok2\n    message: m\n    field: owner\n  - type: limit\n    id: ok3\n    message: m\n    field: tags\n    max_count: 3\n",
    );
    assert!(
        !msgs.iter().any(|m| m.contains("does not read")),
        "known fields must not be rejected: {msgs:?}"
    );
}

/// #1413: two policies sharing one explicit id are a validation error.
#[test]
fn validate_rejects_duplicate_policy_id() {
    let msgs = errors_for(
        "  - type: deny\n    id: SEC-001\n    message: a\n    condition_field: owner\n    condition_value: root\n  - type: deny\n    id: SEC-001\n    message: b\n    condition_field: owner\n    condition_value: root\n",
    );
    assert!(
        msgs.iter()
            .any(|m| m.contains("duplicate policy id") && m.contains("SEC-001")),
        "expected a duplicate policy id error, got {msgs:?}"
    );
}

/// #1413: rules without an id are not duplicates of each other.
#[test]
fn validate_allows_policies_without_id() {
    let msgs = errors_for(
        "  - type: deny\n    message: a\n    condition_field: owner\n    condition_value: root\n  - type: deny\n    message: b\n    condition_field: owner\n    condition_value: root\n",
    );
    assert!(
        !msgs.iter().any(|m| m.contains("duplicate policy id")),
        "got {msgs:?}"
    );
}
