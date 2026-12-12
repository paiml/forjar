//! `gate comply` rule C3 (forjar#1901): one predicate, at least one unmeasured case,
//! and every measure step allowlisted. Pure: it inspects plain inputs and never does I/O.

use std::collections::HashMap;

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

/// C3 for one measure step. A raw shell step is refused. Otherwise `binary`
/// must be a key of `allowlist`, `subcommand` a key of that binary's map, and
/// every flag listed under that subcommand. The first failing check is named.
pub fn check_c3_step(
    raw_shell: bool,
    binary: &str,
    subcommand: &str,
    flags: &[&str],
    allowlist: &HashMap<&str, HashMap<&str, Vec<&str>>>,
) -> Result<(), ForjarError> {
    if raw_shell {
        let msg = "C3: a raw shell step is not allowed; name an allowlisted binary";
        return Err(ForjarError::validation(msg));
    }
    let Some(subcommands) = allowlist.get(binary) else {
        let msg = format!("C3: binary '{binary}' is not in the allowlist");
        return Err(ForjarError::validation(msg));
    };
    let Some(permitted) = subcommands.get(subcommand) else {
        let msg = format!("C3: '{binary}' may not run subcommand '{subcommand}'");
        return Err(ForjarError::validation(msg));
    };
    for flag in flags {
        if !permitted.contains(flag) {
            let msg = format!("C3: '{binary} {subcommand}' may not take flag '{flag}'");
            return Err(ForjarError::validation(msg));
        }
    }
    Ok(())
}
