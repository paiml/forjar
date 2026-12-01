//! The head-bound store receipts the fixtures write into `QUORUM_STORE`, so
//! arm 5 (and gate E) can be MEASURED. Split out of `mod.rs` for its 500-line gate.

use super::{write, PR};
use std::path::Path;

/// The head-bound store receipt for PR #77 at `head`, the shape the store gate
/// accepts (3 lanes, 3 judges, refuted claims, evidence). Written into every
/// fixture's store so arm 5 can be measured.
pub(crate) fn store_receipt_at(store: &Path, head: &str) {
    store_receipt_for(store, PR, head);
}

/// The head-bound store receipt for PR `pr` at `head`, the one the store gate
/// reads from `quorum/<repo>/<pr>/<head>.json` and checks against `pr`.
pub(crate) fn store_receipt_for(store: &Path, pr: u32, head: &str) {
    let v = |l: &str, m: &str| {
        format!(r#"{{"lane":"{l}","model":"{m}","verdict":"PASS","blockers":[]}}"#)
    };
    let body = format!(
        r#"{{"repo":"paiml/forjar","pr":{pr},"sha":"{head}","author_model":"claude-sonnet-5-5","verdicts":[{},{},{}],"quorum":{{"lanes":["a","b","c"],"judges":3,"refuters_per_claim":3,"claims_refuted":2}},"evidence":{{"files":["docs/audits/claims.md"]}}}}"#,
        v("a", "claude-opus-5-5"),
        v("b", "claude-haiku-5-5"),
        v("c", "gemini-3")
    );
    write(
        store,
        &format!("quorum/paiml/forjar/{pr}/{head}.json"),
        &body,
    );
}
