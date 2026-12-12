//! CLI-path tests for `forjar gate verify-proof` (#2033): each runs the shipped
//! binary, so exit status and stderr are what a user sees.

use forjar::core::gate_proof::Bundle;
use forjar::core::gate_token::{check_claims, Claims, Expect};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BUNDLE: &str = r#"{"gate":"g","predicate":"p","contract_commit":"c1","script_hash":"s1","falsifier_target_hash":"f1","falsifier_diff":"d1","green_log":"green","red_log":"red","tools":{"forjar":"aa"},"cases":{"Pass":"Pass"}}"#;

/// One backslash, for building JSON escapes in test text.
const BS: &str = "\\";

fn fixture(dir: &Path, name: &str, body: impl AsRef<[u8]>) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    p
}

fn verify(bundle: &Path, token: Option<&Path>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_forjar"));
    cmd.args(["gate", "verify-proof"]).arg(bundle);
    if let Some(t) = token {
        cmd.arg("--token").arg(t);
    }
    cmd.output().unwrap()
}

/// A token file that is read but is not claims JSON is refused as malformed,
/// naming the file, and never as unsigned.
fn assert_malformed_token(bundle: &Path, token: &Path) {
    let out = verify(bundle, Some(token));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{err}");
    assert!(
        err.contains(&format!(
            "NOT VERIFIED: malformed token {}",
            token.display()
        )),
        "{err}"
    );
    assert!(!err.contains("unsigned"), "{err}");
}

#[test]
fn unreadable_token_is_refused_as_unsigned_naming_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let b = fixture(dir.path(), "bundle.json", BUNDLE);
    let out = verify(&b, Some(&dir.path().join("no-such-token.json")));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.contains("unsigned"), "{err}");
    assert!(err.contains("no-such-token.json"), "{err}");
}

#[test]
fn malformed_bundle_is_refused_with_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let out = verify(&fixture(dir.path(), "broken.json", "{not json"), None);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.contains("malformed"), "{err}");
    assert!(err.contains("broken.json"), "{err}");
}

#[test]
fn token_with_json_escapes_in_a_claim_reaches_the_mismatch_not_unsigned() {
    let dir = tempfile::tempdir().unwrap();
    let bd: Bundle = serde_json::from_str(BUNDLE).unwrap();
    // The repository claim's JSON text holds an escaped quote, an escaped
    // non-ASCII character (the six ASCII characters backslash, u, 0, 0, e, 9)
    // and an escaped backslash.
    let repo = format!("a{BS}\"b{BS}u00e9{BS}{BS}c");
    let token = format!(
        r#"{{"audience":"{}","repository":"{repo}","workflow":"w","ref":"refs/heads/main"}}"#,
        bd.digest()
    );
    let b = fixture(dir.path(), "bundle.json", BUNDLE);
    let t = fixture(dir.path(), "token.json", &token);
    let out = verify(&b, Some(&t));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{err}");
    assert!(err.contains("NOT VERIFIED"), "{err}");
    assert!(
        err.contains("token repository is not the expected repository"),
        "{err}"
    );
    assert!(!err.contains("unsigned"), "{err}");
}

#[test]
fn escaped_audience_decodes_to_the_digest_and_is_not_a_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let bd: Bundle = serde_json::from_str(BUNDLE).unwrap();
    let digest = bd.digest().to_string();
    let mut chars = digest.chars();
    let first = chars.next().unwrap();
    // The digest with its first character spelt as a unicode escape. Decoded,
    // the audience equals the digest; compared raw, it would not.
    let audience = format!("{BS}u{:04x}{}", first as u32, chars.as_str());
    let token = format!(r#"{{"audience":"{audience}","repository":"","workflow":"","ref":""}}"#);
    let b = fixture(dir.path(), "bundle.json", BUNDLE);
    let t = fixture(dir.path(), "token.json", &token);
    let out = verify(&b, Some(&t));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{err}");
    assert!(
        err.contains("claims and freshness checks are not wired yet"),
        "{err}"
    );
    assert!(!err.contains("audience"), "{err}");
}

#[test]
fn non_json_token_is_malformed_naming_the_file_not_unsigned() {
    let dir = tempfile::tempdir().unwrap();
    let b = fixture(dir.path(), "bundle.json", BUNDLE);
    let t = fixture(dir.path(), "token.json", "{not json");
    assert_malformed_token(&b, &t);
}

#[test]
fn non_utf8_token_is_malformed_naming_the_file_not_unsigned() {
    let dir = tempfile::tempdir().unwrap();
    let b = fixture(dir.path(), "bundle.json", BUNDLE);
    let t = fixture(dir.path(), "token.json", [0xFF_u8, 0xFE]);
    assert_malformed_token(&b, &t);
}

#[test]
fn empty_token_is_malformed_naming_the_file_not_unsigned() {
    let dir = tempfile::tempdir().unwrap();
    let b = fixture(dir.path(), "bundle.json", BUNDLE);
    let t = fixture(dir.path(), "token.json", "");
    assert_malformed_token(&b, &t);
}

#[test]
fn whitespace_only_token_is_malformed_naming_the_file_not_unsigned() {
    let dir = tempfile::tempdir().unwrap();
    let b = fixture(dir.path(), "bundle.json", BUNDLE);
    let t = fixture(dir.path(), "token.json", " \n\t ");
    assert_malformed_token(&b, &t);
}

#[test]
fn bundle_with_a_token_prints_not_verified_and_never_exits_zero() {
    let dir = tempfile::tempdir().unwrap();
    let bd: Bundle = serde_json::from_str(BUNDLE).unwrap();
    let token = format!(
        r#"{{"audience":"{}","repository":"r","workflow":"w","ref":"refs/heads/main"}}"#,
        bd.digest()
    );
    let b = fixture(dir.path(), "bundle.json", BUNDLE);
    let t = fixture(dir.path(), "token.json", &token);
    let out = verify(&b, Some(&t));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.contains("NOT VERIFIED"));
}

fn expect_repository(repository: &str) -> Expect<'_> {
    Expect {
        digest: "abc",
        repository,
        workflow: "w",
        default_ref: "r",
    }
}

/// The CLI fixes the expected repository, workflow and ref, so it cannot show
/// whether a claim is compared decoded or raw. This pins that at unit level, in
/// both directions: the decoded text matches, and the raw spelling does not.
#[test]
fn escaped_claim_compares_decoded_text_not_its_raw_spelling() {
    let raw = format!("a{BS}\"b{BS}u00e9{BS}{BS}c");
    let json = format!(r#"{{"audience":"abc","repository":"{raw}","workflow":"w","ref":"r"}}"#);
    let claims: Claims = serde_json::from_str(&json).unwrap();
    let decoded = "a\"b\u{e9}\\c";
    assert_eq!(claims.repository, decoded);
    assert!(check_claims(&claims, &expect_repository(decoded)).is_ok());
    assert!(check_claims(&claims, &expect_repository(&raw)).is_err());
}
