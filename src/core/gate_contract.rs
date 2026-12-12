//! `gate` resource kind: read the bounds a run needs from its contract.
//!
//! A run is bounded by its contract's measure steps, and a contract with
//! params cannot run yet. This reads only that shape: the schema literal, the
//! params list and each step's `timeout_s`. The full contract grammar is a
//! later slice. A contract this cannot read is UNMEASURED, never PASS.

use std::path::Path;
use std::time::Duration;

use super::gate_run::{forjar_unmeasured, run_timeout, GateRun};

#[derive(serde::Deserialize)]
struct Contract {
    schema: String,
    #[serde(default)]
    params: Vec<serde_yaml_ng::Value>,
    measure: Vec<Step>,
}

#[derive(serde::Deserialize)]
struct Step {
    timeout_s: u64,
}

/// What a run needs from its contract: the run-level time budget, and whether
/// the contract declares params.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateContract {
    pub timeout: Duration,
    pub has_params: bool,
}

/// Parse a `gate-contract/v1` document. Any shape error gives `None`: one to
/// eight measure steps, each with `timeout_s` from 1 to 600.
pub fn parse_contract(text: &str) -> Option<GateContract> {
    let c: Contract = serde_yaml_ng::from_str(text).ok()?;
    let steps_ok = (1..=8).contains(&c.measure.len())
        && c.measure.iter().all(|s| (1..=600).contains(&s.timeout_s));
    if c.schema != "gate-contract/v1" || !steps_ok {
        return None;
    }
    let steps: Vec<u64> = c.measure.iter().map(|s| s.timeout_s).collect();
    Some(GateContract {
        timeout: run_timeout(&steps),
        has_params: !c.params.is_empty(),
    })
}

/// Read gate `id`'s contract at `path`. An unreadable or unparseable file is
/// UNMEASURED with reason `contract-unreadable`.
pub fn read_contract(id: &str, path: &Path) -> Result<GateContract, GateRun> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| parse_contract(&text))
        .ok_or_else(|| forjar_unmeasured(id, "contract-unreadable"))
}
