//! CLI-path tests for `forjar gate verify-proof` (#2033): each runs the shipped
//! binary, so exit status and stderr are what a user sees.

use forjar::core::gate_proof::Bundle;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BUNDLE: &str = r#"{"gate":"g","predicate":"p","contract_commit":"c1","script_hash":"s1","falsifier_target_hash":"f1","falsifier_diff":"d1","green_log":"green","red_log":"red","tools":{"forjar":"aa"},"cases":{"Pass":"Pass"}}"#;

fn fixture(dir: &Path, name: &str, body: &str) -> PathBuf {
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
    // The repository claim holds a JSON-escaped quote and a \u escape.
    let token = format!(
        r#"{{"audience":"{}","repository":"a\"bé","workflow":"w","ref":"refs/heads/main"}}"#,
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
fn non_json_token_is_malformed_naming_the_file_not_unsigned() {
    let dir = tempfile::tempdir().unwrap();
    let b = fixture(dir.path(), "bundle.json", BUNDLE);
    let t = fixture(dir.path(), "token.json", "{not json");
    let out = verify(&b, Some(&t));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.contains("malformed"), "{err}");
    assert!(err.contains("token.json"), "{err}");
    assert!(!err.contains("unsigned"), "{err}");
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
