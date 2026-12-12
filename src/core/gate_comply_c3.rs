//! `gate comply` rule C3 (forjar#1901): one predicate, at least one unmeasured case,
//! and measure steps that are allowlisted binaries with permitted subcommands and flags.
//! Pure: it inspects its inputs and never does I/O.

use std::collections::BTreeMap;

use crate::core::error::ForjarError;
use crate::core::gate_proof::Case;

/// C3: a gate has exactly one predicate and at least one unmeasured case. The
/// predicate count is checked first.
pub fn check_c3(predicates: usize, cases: &[Case]) -> Result<(), ForjarError> {
    if predicates != 1 {
        let msg = format!("C3: a gate has exactly one predicate, found {predicates}");
        return Err(ForjarError::validation(msg));
    }
    if !cases.contains(&Case::Unmeasured) {
        let msg = "C3: a gate needs at least one unmeasured case".to_string();
        return Err(ForjarError::validation(msg));
    }
    Ok(())
}

/// C3 measure rule: a measure step is never raw shell, its binary is on the
/// allowlist, and its subcommand and every flag are permitted. `allowlist` maps
/// a binary to its permitted subcommands, and each subcommand to its flags.
pub fn check_c3_measure(
    binary: &str,
    subcommand: &str,
    flags: &[&str],
    allowlist: &BTreeMap<&str, BTreeMap<&str, Vec<&str>>>,
    raw_shell: bool,
) -> Result<(), ForjarError> {
    if raw_shell {
        let msg = "C3: a measure step may not be raw shell".to_string();
        return Err(ForjarError::validation(msg));
    }
    let Some(subcommands) = allowlist.get(binary) else {
        let msg = format!("C3: binary `{binary}` is not on the measure allowlist");
        return Err(ForjarError::validation(msg));
    };
    let Some(permitted) = subcommands.get(subcommand) else {
        let msg = format!("C3: subcommand `{subcommand}` is not permitted for `{binary}`");
        return Err(ForjarError::validation(msg));
    };
    for flag in flags {
        if !permitted.contains(flag) {
            let msg = format!("C3: flag `{flag}` is not permitted for `{binary} {subcommand}`");
            return Err(ForjarError::validation(msg));
        }
    }
    Ok(())
}
