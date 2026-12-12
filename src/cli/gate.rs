//! `forjar gate verify-proof` (#2033). Fails closed: every path returns an error
//! starting `NOT VERIFIED`, since the claims and freshness checks are not wired.

use super::commands::GateCmd;
use crate::core::error::ForjarError;
use crate::core::gate_proof::Bundle;
use crate::core::gate_token::{check_signed, Claims, Expect};
use std::path::Path;

pub(crate) fn dispatch_gate(cmd: GateCmd) -> Result<(), ForjarError> {
    match cmd {
        GateCmd::VerifyProof(a) => verify_proof(&a.bundle, a.token.as_deref()),
    }
}

fn verify_proof(bundle_path: &Path, token_path: Option<&Path>) -> Result<(), ForjarError> {
    let shown = bundle_path.display();
    let text = std::fs::read_to_string(bundle_path)
        .map_err(|e| ForjarError::other(format!("cannot read bundle {shown}: {e}")))?;
    let bundle: Bundle = serde_json::from_str(&text)
        .map_err(|e| ForjarError::validation(format!("malformed bundle {shown}: {e}")))?;
    // A token that is missing or unreadable is absent: unsigned. A token that
    // is read but is not claims JSON is malformed, and names its file.
    let token: Option<Claims> = match token_path {
        None => None,
        Some(p) => match std::fs::read_to_string(p) {
            Err(_) => None,
            Ok(t) => {
                let claims = serde_json::from_str(&t).map_err(|e| {
                    ForjarError::validation(format!(
                        "NOT VERIFIED: malformed token {}: {e}",
                        p.display()
                    ))
                })?;
                Some(claims)
            }
        },
    };
    // The expected repository, workflow and ref are not configured yet.
    let digest = bundle.digest();
    let expect = Expect {
        digest: &digest,
        repository: "",
        workflow: "",
        default_ref: "",
    };
    let reason = match check_signed(token.as_ref(), &expect) {
        Ok(()) => "claims and freshness checks are not wired yet".to_string(),
        Err(e) => match token_path {
            Some(p) if token.is_none() => format!("{} (token file {})", e.message(), p.display()),
            _ => e.message().to_string(),
        },
    };
    Err(ForjarError::validation(format!("NOT VERIFIED: {reason}")))
}
