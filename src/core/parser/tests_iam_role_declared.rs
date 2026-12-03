//! W05a part 1 (forjar#1621): `iam_role` is declared but not yet validated, so every
//! iam_role is refused at parse time. Fails if the refusal arm is removed or weakened.

use super::resource_types::validate_resource_type;
use crate::core::types::*;

#[test]
fn every_iam_role_is_refused_until_its_validator_lands() {
    let mut r = Resource {
        resource_type: ResourceType::IamRole,
        machine: MachineTarget::Single("local".to_string()),
        ..Resource::default()
    };
    r.cloud.iam.role = Some("fleet-webhook".into());
    let mut e = Vec::new();
    validate_resource_type("role", &r, &mut e);
    let m: Vec<String> = e.into_iter().map(|x| x.message).collect();
    assert_eq!(
        m,
        ["resource 'role' (iam_role): not yet validated (W05a part 2)"]
    );
}

#[test]
fn iam_keys_parse_at_top_level_and_read_through_cloud_iam() {
    let yaml = r#"
type: iam_role
machine: local
iam_role: fleet-webhook
iam_path: /service/
"#;
    let r: Resource = serde_yaml_ng::from_str(yaml).unwrap();
    assert_eq!(r.cloud.iam.role.as_deref(), Some("fleet-webhook"));
    assert_eq!(r.cloud.iam.path.as_deref(), Some("/service/"));
}

#[test]
fn iam_keys_serialize_flat_at_top_level() {
    let mut r = Resource::default();
    r.cloud.iam.role = Some("fleet-webhook".into());
    let v = serde_yaml_ng::to_value(&r).unwrap();
    assert_eq!(
        v.get("iam_role").and_then(|x| x.as_str()),
        Some("fleet-webhook")
    );
    assert!(
        v.get("cloud").is_none(),
        "cloud must flatten, not nest: {v:?}"
    );
    assert!(v.get("iam").is_none(), "iam must flatten, not nest: {v:?}");
}
