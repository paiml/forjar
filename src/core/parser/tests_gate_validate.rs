//! `gate` kind, slice 1: schema, validate rules, refusal to run.

use super::resource_types::validate_resource_type;
use super::unknown_fields::detect_unknown_fields;
use super::*;
use crate::core::codegen::{apply_script, check_script, state_query_script};

fn gate(body: &str) -> Vec<String> {
    let r: Resource = serde_yaml_ng::from_str(&format!("type: gate\n{body}")).unwrap();
    let mut errors = Vec::new();
    validate_resource_type("g", &r, &mut errors);
    errors.into_iter().map(|e| e.message).collect()
}

/// Write `forjar.yaml` (one gate under key `g`) and `files` into a temp dir and
/// load it by path; the test process stays in its own working directory.
fn load(
    contract: &str,
    files: &[(&str, &str)],
) -> (tempfile::TempDir, Result<ForjarConfig, String>) {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let y = format!("version: '1.0'\nname: t\nresources:\n  g:\n    type: gate\n    contract: {contract}\n    script: s.sh\n");
    let cfg = dir.path().join("forjar.yaml");
    std::fs::write(&cfg, y).unwrap();
    let r = parse_and_validate(&cfg);
    (dir, r)
}

#[test]
fn valid_gate_validates() {
    let body = "contract: contracts/gates/g.yaml\nscript: gates/a..b.sh\ndepends_on: [a]";
    assert!(gate(body).is_empty());
}

#[test]
fn contract_key_is_a_known_field() {
    let yaml = "resources:\n  g:\n    type: gate\n    contract: c.yaml\n";
    assert!(detect_unknown_fields(yaml).unwrap().is_empty());
}

#[test]
fn each_rule_has_its_own_message() {
    let cases = [
        (
            "script: s.sh",
            "no contract; name exactly one contract file",
        ),
        (
            "contract: [a, b]\nscript: s.sh",
            "contract is a list; name exactly one",
        ),
        (
            "contract: 7\nscript: s.sh",
            "contract must be one path string",
        ),
        ("contract: c.yaml", "no script; name the committed script"),
        (
            "contract: /e/c.yaml\nscript: s",
            "contract path '/e/c.yaml' is empty, absolute or contains '..'",
        ),
        (
            "contract: c.yaml\nscript: ../s",
            "script path '../s' is empty, absolute or contains '..'",
        ),
        (
            "contract: \"\"\nscript: s",
            "contract path '' is empty, absolute or contains '..'",
        ),
        (
            "contract: c.yaml\nscript: \"\"",
            "script path '' is empty, absolute or contains '..'",
        ),
    ];
    for (body, rule) in cases {
        assert_eq!(gate(body), [format!("resource 'g' (gate): {rule}")]);
    }
}

fn config_with_gate() -> ForjarConfig {
    let yaml = "version: '1.0'\nname: t\nresources:\n  g:\n    type: gate\n    contract: c.yaml\n    script: s.sh\n";
    parse_config(yaml).unwrap()
}

#[test]
fn plan_apply_drift_refuse_a_gate() {
    let err = refuse_unrun_gates(&config_with_gate())
        .unwrap_err()
        .into_message();
    assert!(err.starts_with("resource 'g' (gate): the gate kind runs from a later release step"));
    let empty = parse_config("version: '1.0'\nname: t\nresources: {}\n").unwrap();
    assert!(refuse_unrun_gates(&empty).is_ok());
}

#[test]
fn codegen_refuses_a_gate() {
    let r = config_with_gate().resources["g"].clone();
    let errs = [
        apply_script(&r).unwrap_err(),
        check_script(&r).unwrap_err(),
        state_query_script(&r).unwrap_err(),
    ];
    for e in errs {
        assert!(e.contains("'gate' runs from a later release step"), "{e}");
    }
}

#[test]
fn foreign_fields_are_refused_by_name() {
    let errs = gate("contract: c.yaml\nscript: s.sh\ncommand: echo hi\npackages: [a]");
    assert_eq!(
        errs,
        ["resource 'g' (gate): carries fields that belong to another kind: packages, command"]
    );
}

#[test]
fn completion_check_body_is_refused_by_name() {
    let errs = gate("contract: c.yaml\nscript: s.sh\ncompletion_check: echo done");
    assert_eq!(
        errs,
        ["resource 'g' (gate): carries fields that belong to another kind: completion_check"]
    );
}

#[test]
fn contract_is_found_beside_the_config_not_in_the_working_directory() {
    assert!(load("c.yaml", &[("c.yaml", "id: g\nextra: [1]\n")])
        .1
        .is_ok());
}

#[test]
fn id_mismatch_is_refused() {
    let e = load("c.yaml", &[("c.yaml", "id: other\n")]).1.unwrap_err();
    assert!(
        e.contains("resource 'g' (gate): resource key differs from contract id 'other'"),
        "{e}"
    );
}

#[test]
fn missing_contract_file_is_refused() {
    let e = load("nope.yaml", &[]).1.unwrap_err();
    assert!(
        e.contains("resource 'g' (gate): contract file 'nope.yaml' is missing or unreadable"),
        "{e}"
    );
}

#[test]
fn contract_without_an_id_is_refused() {
    let e = load("c.yaml", &[("c.yaml", "title: x\n")]).1.unwrap_err();
    assert!(
        e.contains("resource 'g' (gate): contract file 'c.yaml' has no readable id"),
        "{e}"
    );
}
