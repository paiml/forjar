//! Tests for `gate comply` rule C6 (forjar#1977): host digests equal the pins.

use super::gate_comply_c6::check_c6;
use std::collections::BTreeMap;

fn map(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries.iter().map(|&(k, v)| (k.into(), v.into())).collect()
}

#[rustfmt::skip]
fn pins() -> BTreeMap<String, String> {
    map(&[("forjar", "1.2.0"), ("bashrs", "sha256:aa"), ("pv", "sha256:bb")])
}

fn host_with(tool: &str, digest: &str) -> BTreeMap<String, String> {
    let mut host = pins();
    host.insert(tool.into(), digest.into());
    host
}

fn err_of(pins: &BTreeMap<String, String>, host: &BTreeMap<String, String>) -> String {
    let err = check_c6(pins, host).unwrap_err().to_string();
    assert!(err.starts_with("C6"), "{err}");
    err
}

#[test]
fn matching_host_passes_even_with_unpinned_extras() {
    assert_eq!(check_c6(&pins(), &pins()), Ok(()));
    let mut host = pins();
    host.insert("curl".into(), "8.0.0".into());
    assert_eq!(check_c6(&pins(), &host), Ok(()));
}

#[test]
fn a_differing_digest_fails_and_names_the_tool() {
    let err = err_of(&pins(), &host_with("forjar", "1.2.1"));
    assert!(err.contains("forjar"), "{err}");
}

#[test]
fn a_missing_pinned_tool_fails_and_names_it() {
    let mut host = pins();
    host.remove("pv");
    assert!(err_of(&pins(), &host).contains("pv"));
}

#[test]
fn the_first_offender_in_key_order_is_named() {
    let mut host = host_with("bashrs", "sha256:zz");
    host.insert("forjar".into(), "9.9.9".into());
    let err = err_of(&pins(), &host);
    assert!(err.contains("bashrs") && !err.contains("forjar"), "{err}");
}

#[test]
fn no_pins_fails_with_or_without_a_host() {
    assert!(err_of(&BTreeMap::new(), &pins()).contains("no tool pins"));
    err_of(&BTreeMap::new(), &BTreeMap::new());
}

#[test]
fn a_digest_must_match_exactly_in_case_and_spacing() {
    let err = err_of(&pins(), &host_with("bashrs", "SHA256:AA"));
    assert!(err.contains("bashrs"), "{err}");
    let err = err_of(&pins(), &host_with("pv", "sha256:bb "));
    assert!(err.contains("pv"), "{err}");
}
