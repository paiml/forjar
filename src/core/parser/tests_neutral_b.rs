//! FJ-SERVERLESS-001 W01d (round-3): hard-error `parse_and_validate` paths,
//! templated typed values (`{{params.*}}` / `{{inputs.*}}`), and dispatch symmetry.

use super::{parse_and_validate, parse_and_validate_opts};
use crate::core::codegen::apply_script;
use crate::core::types::{Resource, ResourceType};

fn write_temp_yaml(dir: &tempfile::TempDir, name: &str, body: &str) -> std::path::PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, body).expect("write temp yaml");
    path
}

fn config_with_resource(extra: &str) -> String {
    format!(
        "version: \"1.0\"\nname: neutral-test\nresources:\n  r:\n    machine: localhost\n{extra}"
    )
}

#[test]
fn parse_and_validate_hard_errors_on_neutral_violations() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cases = [
        (
            "misspelt.yaml",
            "    type: function\n    fn_memroy_mb: 256\n",
            "fn_memroy_mb",
        ),
        (
            "cross_type.yaml",
            "    type: function\n    queue_name: q\n",
            "queue_name",
        ),
        (
            "wrong_type.yaml",
            "    type: function\n    fn_memory_mb: not-a-number\n",
            "resource 'r' (function)",
        ),
        (
            "non_neutral.yaml",
            "    type: file\n    path: /tmp/x\n    log_name: x\n",
            "only valid on neutral types",
        ),
        (
            "nested_wf_routes.yaml",
            "    type: workflow\n    wf_routes:\n      - {consumer: a, queue: q, dead_letter: d, bogus_rt: 1}\n",
            "bogus_rt",
        ),
        (
            "nested_grants.yaml",
            "    type: service_identity\n    identity_grants:\n      - {to: router, verb: [start]}\n",
            "verb",
        ),
    ];

    for (file, body, expected) in cases {
        let path = write_temp_yaml(&dir, file, &config_with_resource(body));
        let err =
            parse_and_validate(&path).expect_err(&format!("{file} must fail parse_and_validate"));
        assert!(
            err.contains(expected),
            "{file}: expected '{expected}' in error: {err}"
        );
        // Even with deny_unknown=false, neutral spec violations remain hard errors.
        let err_lenient = parse_and_validate_opts(&path, false).expect_err(&format!(
            "{file} must fail parse_and_validate_opts(_, false)"
        ));
        assert!(
            err_lenient.contains(expected),
            "{file} (deny_unknown=false): expected '{expected}' in error: {err_lenient}"
        );
    }
}

#[test]
fn parse_and_validate_hard_errors_on_included_and_recipe_neutral_violations() {
    let dir = tempfile::tempdir().expect("tempdir");

    // 1. Violation inside an included config file.
    write_temp_yaml(
        &dir,
        "bad_inc.yaml",
        &config_with_resource("    type: queue\n    queue_ordred: true\n"),
    );
    let main_inc = write_temp_yaml(
        &dir,
        "main_inc.yaml",
        "version: \"1.0\"\nname: main\nincludes:\n  - bad_inc.yaml\nresources: {}\n",
    );
    let err = parse_and_validate(&main_inc).expect_err("bad include must fail");
    assert!(
        err.contains("queue_ordred"),
        "expected queue_ordred in include error: {err}"
    );

    // 2. Violation inside a recipe file.
    let recipes_dir = dir.path().join("recipes");
    std::fs::create_dir_all(&recipes_dir).expect("mkdir recipes");
    std::fs::write(
        recipes_dir.join("bad_neutral.yaml"),
        "recipe:\n  name: bad_neutral\n  version: \"1.0\"\nresources:\n  f:\n    type: file\n    path: /tmp/x\n    fn_name: wrong\n",
    )
    .expect("write recipe");
    let main_rec = write_temp_yaml(
        &dir,
        "main_rec.yaml",
        "version: \"1.0\"\nname: main\nresources:\n  use_bad:\n    type: recipe\n    machine: localhost\n    recipe: bad_neutral\n",
    );
    let err = parse_and_validate(&main_rec).expect_err("bad recipe must fail");
    assert!(
        err.contains("only valid on neutral types"),
        "expected neutral error in recipe: {err}"
    );
}

#[test]
fn parse_and_validate_accepts_templated_typed_neutral_values() {
    let dir = tempfile::tempdir().expect("tempdir");
    let yaml = r#"
version: "1.0"
name: templated-neutral
params:
  mem: "256"
  ordered: "true"
  days: "30"
resources:
  fn_r:
    type: function
    machine: localhost
    fn_memory_mb: "{{params.mem}}"
    fn_tracing: "{{params.ordered}}"
    fn_env:
      public: "{{params.ordered}}"
    fn_endpoint:
      public: "{{params.ordered}}"
      max_body_kb: "{{params.mem}}"
  q_r:
    type: queue
    machine: localhost
    queue_ordered: "{{inputs.ordered}}"
    queue_retention_s: "{{params.days}}"
  log_r:
    type: log_sink
    machine: localhost
    log_retention_days: "{{params.days}}"
"#;
    let path = write_temp_yaml(&dir, "templated.yaml", yaml);
    let cfg = parse_and_validate(&path).expect("templated neutral values must pass");
    assert_eq!(cfg.resources.len(), 3);
}

#[test]
fn parse_and_validate_rejects_misspelt_or_cross_type_templated_keys_and_literal_bad_types() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cases = [
        (
            "misspelt_tpl.yaml",
            "    type: function\n    fn_memroy_mb: \"{{params.mem}}\"\n",
            "fn_memroy_mb",
        ),
        (
            "cross_type_tpl.yaml",
            "    type: function\n    queue_ordered: \"{{inputs.ordered}}\"\n",
            "queue_ordered",
        ),
        (
            "literal_bad_type.yaml",
            "    type: function\n    fn_memory_mb: not-a-number\n",
            "resource 'r' (function)",
        ),
    ];

    for (file, body, expected) in cases {
        let path = write_temp_yaml(&dir, file, &config_with_resource(body));
        let err =
            parse_and_validate(&path).expect_err(&format!("{file} must fail parse_and_validate"));
        assert!(
            err.contains(expected),
            "{file}: expected '{expected}' in error: {err}"
        );
    }
}

#[test]
fn apply_script_refuses_neutral_before_unresolved_secret_check() {
    let r = Resource {
        resource_type: ResourceType::Function,
        content: Some("API_KEY={{secrets.token}}".to_string()),
        ..Default::default()
    };
    let err = apply_script(&r).expect_err("neutral apply must refuse");
    assert!(
        err.contains("W08") && err.contains("function"),
        "expected neutral not_implemented_until error before secret check, got: {err}"
    );
}
