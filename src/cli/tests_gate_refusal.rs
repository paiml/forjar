//! plan, apply and drift each refuse a config holding a gate, through their own
//! config loader (deleting the call in that command turns its test red).

use super::apply::load_apply_config;
use super::drift::load_drift_config;
use super::plan::cmd_plan;

const WANT: &str = "resource 'g' (gate): the gate kind runs from a later release step";

fn refused<T>(r: Result<T, String>) {
    let e = r.err().expect("a gate must be refused");
    assert!(e.starts_with(WANT), "{e}");
}

fn gate_config() -> (tempfile::TempDir, std::path::PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let cfg = d.path().join("forjar.yaml");
    let y = "version: \"1.0\"\nname: t\nresources:\n  g:\n    type: gate\n    contract: c.yaml\n    script: s.sh\n";
    std::fs::write(&cfg, y).unwrap();
    std::fs::write(d.path().join("c.yaml"), "id: g\n").unwrap();
    (d, cfg)
}

#[test]
fn plan_refuses_a_gate() {
    let (d, cfg) = gate_config();
    let s = d.path();
    refused(cmd_plan(
        &cfg,
        s,
        None,
        None,
        None,
        false,
        false,
        None,
        None,
        None,
        true,
        None,
        false,
        &[],
        None,
        false,
        None,
    ));
}

#[test]
fn apply_refuses_a_gate() {
    refused(load_apply_config(&gate_config().1, None, None));
}

#[test]
fn drift_refuses_a_gate() {
    refused(load_drift_config(Some(&gate_config().1), None));
}
