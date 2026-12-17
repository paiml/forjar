//! `has_digest`: a `cloud_instance` image must pin a bare lowercase sha256
//! digest after `@sha256:`, so the launched image is the one that was audited.

use super::*;

fn digest_hex() -> String {
    "0123456789abcdef".repeat(4)
}

#[test]
fn has_digest_accepts_name_with_lowercase_64_hex() {
    assert!(has_digest(&format!("img@sha256:{}", digest_hex())));
}

#[test]
fn has_digest_refuses_empty_name() {
    assert!(!has_digest(&format!("@sha256:{}", digest_hex())));
}

#[test]
fn has_digest_refuses_wrong_length() {
    assert!(!has_digest(&format!("img@sha256:{}", &digest_hex()[1..])));
}

#[test]
fn has_digest_refuses_uppercase_hex() {
    assert!(!has_digest(&format!(
        "img@sha256:{}",
        digest_hex().to_uppercase()
    )));
}

#[test]
fn has_digest_refuses_tag_without_digest() {
    assert!(!has_digest("img:latest"));
}
