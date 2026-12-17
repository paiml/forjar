//! Stem column cut in `proof_status::format_text`.

use provable_contracts::proof_status::{format_text, proof_status_report};
use provable_contracts::schema::parse_contract_str;

const CONTRACT: &str = r#"
metadata:
  version: "1.0.0"
  description: "Test"
  references: ["Paper"]
equations:
  f:
    formula: "f(x) = x"
proof_obligations:
falsification_tests:
kani_harnesses:
"#;

#[test]
fn format_text_cuts_a_long_stem_to_35_bytes() {
    let contract = parse_contract_str(CONTRACT).unwrap();
    let stem = format!("{}TAILMARK", "a".repeat(35));
    let text = format_text(&proof_status_report(&[(stem, &contract)], None, false));
    assert!(text.contains(&format!("{} ", "a".repeat(35))));
    assert!(!text.contains("TAILMARK"));
}
