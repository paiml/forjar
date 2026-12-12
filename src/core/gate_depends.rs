//! `depends_on` gate check: a dependent runs only when every gate it names PASSes.

use std::collections::{BTreeMap, BTreeSet};

use crate::core::gate_run::Outcome;

/// First dep that is a gate whose verdict is not PASS (FAIL, UNMEASURED or none).
pub fn first_blocking_gate<'a>(
    deps: &'a [String],
    gates: &BTreeSet<&str>,
    verdicts: &BTreeMap<&str, Outcome>,
) -> Option<&'a str> {
    deps.iter()
        .map(String::as_str)
        .find(|dep| gates.contains(dep) && verdicts.get(dep) != Some(&Outcome::Pass))
}
