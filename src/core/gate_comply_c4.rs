//! `gate comply`, rule C4 over every gate (forjar#2026).
//!
//! Each gate's proof lookup is `check_c4` in `gate_proof`; this maps it over
//! the gates given. Pure: no I/O.

use crate::core::error::ForjarError;
use crate::core::gate_proof::{check_c4, Bundle, Current};

/// One gate's C4 inputs: its id, its proof if one exists, and the current
/// hashes of its contract.
pub struct GateC4<'a> {
    pub id: &'a str,
    pub proof: Option<&'a Bundle>,
    pub now: &'a Current,
}

/// C4 over every gate, as `(id, result)` pairs in the order the gates are
/// given. An empty list gives an empty result.
pub fn check_c4_all(gates: &[GateC4<'_>]) -> Vec<(String, Result<(), ForjarError>)> {
    gates
        .iter()
        .map(|g| (g.id.to_string(), check_c4(g.proof, g.now)))
        .collect()
}
