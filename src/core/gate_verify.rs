//! `gate verify-proof` pipeline (forjar#2088): claims, binding, freshness, cases,
//! in that order; the first refusal wins. Pure: no I/O, no signature check.
//! The digest the token must name is recomputed from the bundle presented.

use crate::core::error::ForjarError;
use crate::core::gate_proof::{check_bundle_digest, check_fresh, Bundle, Current, Stale};
use crate::core::gate_token::{check_signed, Claims, Expect};

/// The values the signing token must carry, besides the bundle digest.
pub struct Pins<'a> {
    pub repository: &'a str,
    pub workflow: &'a str,
    pub default_ref: &'a str,
}

/// Runs every verification step over `bundle` and returns the first refusal.
pub fn verify(
    bundle: &Bundle,
    token: Option<&Claims>,
    pins: &Pins<'_>,
    gate: &str,
    now: &Current,
) -> Result<(), ForjarError> {
    let digest = bundle.digest();
    let expect = Expect {
        digest: &digest,
        repository: pins.repository,
        workflow: pins.workflow,
        default_ref: pins.default_ref,
    };
    check_signed(token, &expect)?;
    check_bundle_digest(bundle, &digest, gate)?;
    check_fresh(bundle, now).map_err(|stale| match stale {
        Stale::Field(f) => ForjarError::validation(format!("proof is stale: {f} changed")),
        Stale::Tool(t) => ForjarError::validation(format!("proof is stale: tool {t} changed")),
    })?;
    bundle
        .check_cases()
        .map_err(|r| ForjarError::validation(r.to_string()))
}
