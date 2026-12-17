//! Edge-case tests for the bundle size drift check in `wasm_types`.
use super::*;

#[test]
fn bundle_drift_zero_previous_size_never_flags_growth() {
    let budget = WasmSizeBudget::default();
    let d = BundleSizeDrift::check(&budget, 90 * 1024, Some(0));
    assert!(!d.exceeds_growth_limit);
    assert!(d.is_ok());
}

#[test]
fn bundle_drift_growth_of_exactly_twenty_percent_is_not_flagged() {
    let big = WasmSizeBudget {
        core_kb: 200,
        ..Default::default()
    };
    let d = BundleSizeDrift::check(&big, 120 * 1024, Some(100 * 1024));
    assert!(!d.exceeds_growth_limit);
    assert!(d.is_ok());
}

#[test]
fn bundle_drift_growth_just_over_twenty_percent_is_flagged() {
    let big = WasmSizeBudget {
        core_kb: 200,
        ..Default::default()
    };
    let d = BundleSizeDrift::check(&big, 121 * 1024, Some(100 * 1024));
    assert!(d.exceeds_growth_limit);
    assert!(!d.is_ok());
}

#[test]
fn bundle_drift_display_zero_previous_reports_zero_percent() {
    let budget = WasmSizeBudget::default();
    let d = BundleSizeDrift::check(&budget, 90 * 1024, Some(0));
    assert_eq!(d.to_string(), "OK: 90 KB / 100 KB budget (prev: 0 KB, +0%)");
}
