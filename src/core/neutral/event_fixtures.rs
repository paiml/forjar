//! FJ-SERVERLESS-001 W21: Canonical webhook/queue event fixtures and
//! GitHub `X-Hub-Signature-256` HMAC-SHA256 signing & constant-time verification (§6.1).

use crate::core::error::ForjarError;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::collections::BTreeMap;
use std::fmt;

type HmacSha256 = Hmac<Sha256>;

/// Deterministic test secret used for local `forjar local function invoke --fixture`.
pub const TEST_WEBHOOK_SECRET: &str = "forjar-local-test-webhook-secret";

/// Typed errors for fixture lookup and webhook signature verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixtureError {
    UnknownFixture(String),
    EmptySecret,
    MissingPrefix,
    InvalidHex(String),
    SignatureMismatch,
}

impl fmt::Display for FixtureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownFixture(name) => write!(f, "unknown event fixture: '{name}'"),
            Self::EmptySecret => write!(f, "webhook signing secret must not be empty"),
            Self::MissingPrefix => write!(f, "signature must start with 'sha256='"),
            Self::InvalidHex(s) => write!(f, "invalid signature hex: '{s}'"),
            Self::SignatureMismatch => write!(f, "HMAC-SHA256 signature verification failed"),
        }
    }
}

impl std::error::Error for FixtureError {}

impl From<FixtureError> for ForjarError {
    fn from(err: FixtureError) -> Self {
        ForjarError::validation(err.to_string())
    }
}

/// Shipped event fixture kinds (§6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FixtureKind {
    PrOpened,
    PrSynchronize,
    PrLabeled,
    PrClosed,
    PrReview,
    Push,
    CheckRun,
    CheckSuite,
    WorkflowRun,
    WorkflowJob,
    IssueComment,
    SqsBatch,
    PubSubPush,
}

impl FixtureKind {
    /// All canonical fixture variants shipped with forjar.
    pub const ALL: &'static [Self] = &[
        Self::PrOpened,
        Self::PrSynchronize,
        Self::PrLabeled,
        Self::PrClosed,
        Self::PrReview,
        Self::Push,
        Self::CheckRun,
        Self::CheckSuite,
        Self::WorkflowRun,
        Self::WorkflowJob,
        Self::IssueComment,
        Self::SqsBatch,
        Self::PubSubPush,
    ];

    /// Stable CLI name used by `forjar local function invoke --fixture <name>`.
    pub fn name(self) -> &'static str {
        match self {
            Self::PrOpened => "pull_request.opened",
            Self::PrSynchronize => "pull_request.synchronize",
            Self::PrLabeled => "pull_request.labeled",
            Self::PrClosed => "pull_request.closed",
            Self::PrReview => "pull_request_review",
            Self::Push => "push",
            Self::CheckRun => "check_run",
            Self::CheckSuite => "check_suite",
            Self::WorkflowRun => "workflow_run",
            Self::WorkflowJob => "workflow_job",
            Self::IssueComment => "issue_comment",
            Self::SqsBatch => "sqs_receive_batch",
            Self::PubSubPush => "pubsub_push",
        }
    }

    /// Resolve a CLI fixture name to its typed variant.
    pub fn parse_name(name: &str) -> Result<Self, FixtureError> {
        Self::ALL
            .iter()
            .copied()
            .find(|k| k.name() == name)
            .ok_or_else(|| FixtureError::UnknownFixture(name.into()))
    }
}

/// One signed event fixture with headers and raw JSON body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventFixture {
    pub name: &'static str,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

/// Compute GitHub's `X-Hub-Signature-256` header (`sha256=<64 lowercase hex>`).
pub fn sign_github_payload(secret: &str, body: &[u8]) -> Result<String, FixtureError> {
    if secret.is_empty() {
        return Err(FixtureError::EmptySecret);
    }
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).map_err(|_| FixtureError::EmptySecret)?;
    mac.update(body);
    let digest = mac.finalize().into_bytes();
    let mut hex = String::with_capacity(7 + digest.len() * 2);
    hex.push_str("sha256=");
    const LUT: &[u8; 16] = b"0123456789abcdef";
    for &b in &digest {
        hex.push(LUT[(b >> 4) as usize] as char);
        hex.push(LUT[(b & 0x0f) as usize] as char);
    }
    Ok(hex)
}

/// Verify a GitHub `X-Hub-Signature-256` header using constant-time HMAC comparison.
pub fn verify_github_signature(
    secret: &str,
    body: &[u8],
    header: &str,
) -> Result<(), FixtureError> {
    if secret.is_empty() {
        return Err(FixtureError::EmptySecret);
    }
    let hex_sig = header
        .strip_prefix("sha256=")
        .ok_or(FixtureError::MissingPrefix)?;
    let sig_bytes = decode_hex32(hex_sig)?;
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).map_err(|_| FixtureError::EmptySecret)?;
    mac.update(body);
    mac.verify_slice(&sig_bytes)
        .map_err(|_| FixtureError::SignatureMismatch)
}

/// Build a canonical signed `EventFixture` for `kind` using `secret`.
pub fn build_fixture(kind: FixtureKind, secret: &str) -> Result<EventFixture, FixtureError> {
    let (gh_event, body) = fixture_payload(kind);
    let mut headers = BTreeMap::new();
    headers.insert("content-type".into(), "application/json".into());
    if let Some(ev) = gh_event {
        headers.insert("x-github-event".into(), ev.into());
        headers.insert(
            "x-github-delivery".into(),
            format!("00000000-0000-4000-8000-{:012x}", kind as usize + 1),
        );
        headers.insert(
            "x-hub-signature-256".into(),
            sign_github_payload(secret, body.as_bytes())?,
        );
    }
    Ok(EventFixture {
        name: kind.name(),
        headers,
        body: body.into(),
    })
}

fn fixture_payload(kind: FixtureKind) -> (Option<&'static str>, &'static str) {
    match kind {
        FixtureKind::PrOpened => (
            Some("pull_request"),
            r#"{"action":"opened","number":42,"repository":{"full_name":"paiml/forjar"}}"#,
        ),
        FixtureKind::PrSynchronize => (
            Some("pull_request"),
            r#"{"action":"synchronize","number":42,"after":"abcdef123456"}"#,
        ),
        FixtureKind::PrLabeled => (
            Some("pull_request"),
            r#"{"action":"labeled","number":42,"label":{"name":"merge-queue"}}"#,
        ),
        FixtureKind::PrClosed => (
            Some("pull_request"),
            r#"{"action":"closed","number":42,"pull_request":{"merged":true}}"#,
        ),
        FixtureKind::PrReview => (
            Some("pull_request_review"),
            r#"{"action":"submitted","review":{"state":"approved"}}"#,
        ),
        FixtureKind::Push => (
            Some("push"),
            r#"{"ref":"refs/heads/main","after":"1234567890ab"}"#,
        ),
        FixtureKind::CheckRun => (
            Some("check_run"),
            r#"{"action":"completed","check_run":{"name":"ci","conclusion":"success"}}"#,
        ),
        FixtureKind::CheckSuite => (
            Some("check_suite"),
            r#"{"action":"completed","check_suite":{"conclusion":"success"}}"#,
        ),
        FixtureKind::WorkflowRun => (
            Some("workflow_run"),
            r#"{"action":"completed","workflow_run":{"name":"CI","conclusion":"success"}}"#,
        ),
        FixtureKind::WorkflowJob => (
            Some("workflow_job"),
            r#"{"action":"queued","workflow_job":{"name":"test","labels":["self-hosted"]}}"#,
        ),
        FixtureKind::IssueComment => (
            Some("issue_comment"),
            r#"{"action":"created","comment":{"body":"/merge"}}"#,
        ),
        FixtureKind::SqsBatch => (
            None,
            r#"{"Records":[{"messageId":"m-1","body":"{\"delivery\":\"1\"}"}]}"#,
        ),
        FixtureKind::PubSubPush => (
            None,
            r#"{"message":{"messageId":"p-1","data":"eyJkZWxpdmVyeSI6IjEifQ=="}}"#,
        ),
    }
}

fn decode_hex32(s: &str) -> Result<[u8; 32], FixtureError> {
    if s.len() != 64 {
        return Err(FixtureError::InvalidHex(s.into()));
    }
    let mut out = [0u8; 32];
    let b = s.as_bytes();
    for i in 0..32 {
        let hi = nibble(b[i * 2]).ok_or_else(|| FixtureError::InvalidHex(s.into()))?;
        let lo = nibble(b[i * 2 + 1]).ok_or_else(|| FixtureError::InvalidHex(s.into()))?;
        out[i] = (hi << 4) | lo;
    }
    Ok(out)
}

fn nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_fixture_is_valid_json_and_verifies_with_test_secret() {
        assert_eq!(FixtureKind::ALL.len(), 13);
        for &kind in FixtureKind::ALL {
            assert_eq!(FixtureKind::parse_name(kind.name()).expect("parse"), kind);
            let fx = build_fixture(kind, TEST_WEBHOOK_SECRET).expect("build");
            let parsed: serde_json::Value =
                serde_json::from_str(&fx.body).expect("fixture body must be valid JSON");
            assert!(parsed.is_object());
            if let Some(sig) = fx.headers.get("x-hub-signature-256") {
                verify_github_signature(TEST_WEBHOOK_SECRET, fx.body.as_bytes(), sig)
                    .expect("fixture signature must verify");
                assert!(matches!(
                    verify_github_signature("wrong-secret", fx.body.as_bytes(), sig),
                    Err(FixtureError::SignatureMismatch)
                ));
            }
        }
    }

    #[test]
    fn rejects_bad_fixture_names_empty_secrets_and_malformed_signatures() {
        assert!(matches!(
            FixtureKind::parse_name("nope"),
            Err(FixtureError::UnknownFixture(_))
        ));
        assert!(matches!(
            sign_github_payload("", b"{}"),
            Err(FixtureError::EmptySecret)
        ));
        assert!(matches!(
            verify_github_signature("", b"{}", "sha256=00"),
            Err(FixtureError::EmptySecret)
        ));
        assert!(matches!(
            verify_github_signature("sec", b"{}", "md5=deadbeef"),
            Err(FixtureError::MissingPrefix)
        ));
        assert!(matches!(
            verify_github_signature("sec", b"{}", "sha256=not-64-hex"),
            Err(FixtureError::InvalidHex(_))
        ));
        let bad_hi = format!("sha256=Z{}", "0".repeat(63));
        assert!(matches!(
            verify_github_signature("sec", b"{}", &bad_hi),
            Err(FixtureError::InvalidHex(_))
        ));
        let bad_lo = format!("sha256=0Z{}", "0".repeat(62));
        assert!(matches!(
            verify_github_signature("sec", b"{}", &bad_lo),
            Err(FixtureError::InvalidHex(_))
        ));
        let err: ForjarError = FixtureError::SignatureMismatch.into();
        assert!(err.to_string().contains("HMAC-SHA256"));
    }
}
