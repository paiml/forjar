//! Tests: drift report rows name their machine (forjar#488).

use super::drift_report::render_finding;
use crate::core::types::ResourceType;
use crate::tripwire::drift::DriftFinding;

#[test]
fn render_finding_json_row_carries_machine_and_hashes() {
    let finding = DriftFinding {
        resource_id: "bashrc".to_string(),
        resource_type: ResourceType::File,
        expected_hash: "aaa".to_string(),
        actual_hash: "bbb".to_string(),
        detail: "changed".to_string(),
    };
    let mut rows = Vec::new();
    render_finding("gx10", &finding, String::new(), true, &mut rows);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["machine"], "gx10");
    assert_eq!(rows[0]["resource"], "bashrc");
    assert_eq!(rows[0]["expected_hash"], "aaa");
    assert_eq!(rows[0]["actual_hash"], "bbb");
    assert_eq!(rows[0]["detail"], "changed");
}
