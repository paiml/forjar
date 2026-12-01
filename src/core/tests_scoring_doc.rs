//! Tests for scoring v2 — DOC dimension and composite computation.

use super::scoring::*;
use super::tests_scoring::*;
use super::types::*;

// ============================================================================
// DOC dimension tests (v2: 15% weight, quality signals)
// ============================================================================

#[test]
fn documentation_with_description() {
    let mut config = minimal_config();
    config.description = Some("A great config for web servers".to_string());

    let input = static_input();
    let result = compute(&config, &input);
    let doc = result.dimensions.iter().find(|d| d.code == "DOC").unwrap();
    // 15 (description present) + 0 (no header, no kebab name)
    assert_eq!(doc.score, 15);
    assert_eq!(doc.weight, 0.15, "v2 DOC weight should be 15%");
}

#[test]
fn documentation_with_raw_yaml_headers() {
    let mut config = minimal_config();
    config.name = "cis-hardening".to_string();
    config.description = Some("CIS benchmark hardening".to_string());

    let raw = "# Recipe: CIS hardening\n# Tier: 2+3\n# Idempotency: strong\n# Budget: 30s\nversion: '1.0'\n";
    let input = ScoringInput {
        status: "qualified".to_string(),
        idempotency: "strong".to_string(),
        budget_ms: 0,
        runtime: None,
        raw_yaml: Some(raw.to_string()),
    };
    let result = compute(&config, &input);
    let doc = result.dimensions.iter().find(|d| d.code == "DOC").unwrap();
    // 8 (Recipe) + 8 (Tier) + 8 (Idempotency) + 8 (Budget) + 15 (description) + 3 (kebab-case) + 15 (≥3 unique comments) = 65
    assert_eq!(doc.score, 65);
}

#[test]
fn documentation_generic_name_no_bonus() {
    let mut config = minimal_config();
    config.name = "unnamed".to_string();
    config.description = None;
    let input = static_input();
    let result = compute(&config, &input);
    let doc = result.dimensions.iter().find(|d| d.code == "DOC").unwrap();
    assert_eq!(doc.score, 0);
}

fn dim(score: u32, weight: f64) -> DimensionScore {
    DimensionScore {
        code: "X",
        name: "test",
        score,
        weight,
    }
}

#[test]
fn compute_composite_empty_is_zero() {
    assert_eq!(compute_composite(&[]), 0);
}

#[test]
fn compute_composite_zero_weight_is_zero() {
    let dims = [dim(90, 0.0), dim(40, 0.0)];
    assert_eq!(compute_composite(&dims), 0);
}

#[test]
fn compute_composite_equal_weights_is_rounded_mean() {
    // mean of 10 and 11 is 10.5; .round() gives 11, truncation would give 10
    let dims = [dim(10, 1.0), dim(11, 1.0)];
    assert_eq!(compute_composite(&dims), 11);
}

#[test]
fn compute_composite_respects_weights() {
    // (100*3 + 0*1) / 4 = 75
    let dims = [dim(100, 3.0), dim(0, 1.0)];
    assert_eq!(compute_composite(&dims), 75);
}
