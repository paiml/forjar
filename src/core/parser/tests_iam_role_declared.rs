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
    r.iam.role = Some("fleet-webhook".into());
    let mut e = Vec::new();
    validate_resource_type("role", &r, &mut e);
    let m: Vec<String> = e.into_iter().map(|x| x.message).collect();
    assert_eq!(
        m,
        ["resource 'role' (iam_role): not yet validated (W05a part 2)"]
    );
}
