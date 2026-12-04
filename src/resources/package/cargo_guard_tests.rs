//! Direct unit tests for the cargo charset guards in `cargo.rs`. These guards
//! keep crate names, features and versions shell-safe before they are
//! interpolated into a generated script.

use super::*;

#[test]
fn cargo_token_accepts_crate_and_feature_names() {
    assert!(is_safe_cargo_token("serde"));
    assert!(is_safe_cargo_token("serde_json"));
    assert!(is_safe_cargo_token("tokio-util"));
    assert!(is_safe_cargo_token("a.b"));
}

#[test]
fn cargo_token_rejects_empty_and_shell_metacharacters() {
    assert!(!is_safe_cargo_token(""));
    assert!(!is_safe_cargo_token("$(id)"));
    assert!(!is_safe_cargo_token("a`b"));
    assert!(!is_safe_cargo_token("a;b"));
    assert!(!is_safe_cargo_token("a b"));
    assert!(!is_safe_cargo_token("a\"b"));
    assert!(!is_safe_cargo_token("a/b"));
}

#[test]
fn cargo_token_rejects_non_ascii_letters() {
    assert!(!is_safe_cargo_token("café"));
}

#[test]
fn cargo_version_accepts_caret_tilde_wildcard_and_prerelease() {
    assert!(is_safe_cargo_version("1.2.3"));
    assert!(is_safe_cargo_version("^1.2"));
    assert!(is_safe_cargo_version("~1.0"));
    assert!(is_safe_cargo_version("1.*"));
    assert!(is_safe_cargo_version("1.0.0-rc.1+build.5"));
}

#[test]
fn cargo_version_rejects_empty_operators_and_shell_syntax() {
    assert!(!is_safe_cargo_version(""));
    // `>` and `=` are outside the charset, so comparison operators are refused.
    assert!(!is_safe_cargo_version(">=1.0"));
    assert!(!is_safe_cargo_version("1,2"));
    assert!(!is_safe_cargo_version("1 .2"));
    assert!(!is_safe_cargo_version("$(id)"));
    assert!(!is_safe_cargo_version("1;rm"));
}
