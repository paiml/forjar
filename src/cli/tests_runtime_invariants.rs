//! Tests: FJ-1421 runtime invariant monitors.

#![allow(unused_imports)]
use super::helpers::*;
use super::runtime_invariants::*;
use std::path::Path;

#[cfg(test)]
mod tests {
    use super::*;

    fn write_config(dir: &Path, yaml: &str) -> std::path::PathBuf {
        let p = dir.join("forjar.yaml");
        std::fs::write(&p, yaml).unwrap();
        p
    }

    #[test]
    fn test_invariants_basic() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let p = write_config(
            dir.path(),
            r#"
version: "1.0"
name: test
machines:
  local:
    hostname: local
    addr: 127.0.0.1
resources:
  pkg:
    type: package
    machine: local
    provider: apt
    packages: [curl]
    tags: [infra]
"#,
        );
        let _ = cmd_invariants(&p, &state, false);
    }

    #[test]
    fn test_invariants_json() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let p = write_config(
            dir.path(),
            r#"
version: "1.0"
name: test
machines:
  local:
    hostname: local
    addr: 127.0.0.1
resources:
  cfg:
    type: file
    machine: local
    path: /etc/test.conf
    content: "hello"
    tags: [config]
"#,
        );
        let _ = cmd_invariants(&p, &state, true);
    }

    #[test]
    fn test_invariants_policy_require_tags() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let p = write_config(
            dir.path(),
            r#"
version: "1.0"
name: test
machines:
  local:
    hostname: local
    addr: 127.0.0.1
resources:
  pkg:
    type: package
    machine: local
    provider: apt
    packages: [curl]
policies:
  - type: require
    message: "all resources must be tagged"
    field: tags
"#,
        );
        let result = cmd_invariants(&p, &state, false);
        assert!(result.is_err());
    }

    #[test]
    fn test_invariants_deny_condition() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let p = write_config(
            dir.path(),
            r#"
version: "1.0"
name: test
machines:
  local:
    hostname: local
    addr: 127.0.0.1
resources:
  task:
    type: task
    machine: local
    command: "evil-cmd"
    tags: [bad]
policies:
  - type: deny
    message: "no evil commands"
    condition_field: command
    condition_value: "evil-cmd"
"#,
        );
        let result = cmd_invariants(&p, &state, false);
        assert!(result.is_err());
    }

    #[test]
    fn test_invariants_service_has_name() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let p = write_config(
            dir.path(),
            r#"
version: "1.0"
name: test
machines:
  local:
    hostname: local
    addr: 127.0.0.1
resources:
  web:
    type: service
    machine: local
    name: nginx
    command: "nginx"
    tags: [web]
"#,
        );
        let _ = cmd_invariants(&p, &state, true);
    }

    #[test]
    fn test_invariant_status_display() {
        assert_eq!(format!("{}", InvariantStatus::Satisfied), "SATISFIED");
        assert_eq!(format!("{}", InvariantStatus::Violated), "VIOLATED");
        assert_eq!(format!("{}", InvariantStatus::Unknown), "UNKNOWN");
    }

    #[test]
    fn require_owner_invariant_is_violated_when_owner_missing() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let p = write_config(
            dir.path(),
            r#"
version: "1.0"
name: test
machines:
  local:
    hostname: local
    addr: 127.0.0.1
resources:
  cfg:
    type: file
    machine: local
    path: /etc/app.conf
policies:
  - type: require
    message: "files need an owner"
    field: owner
"#,
        );
        assert!(cmd_invariants(&p, &state, false).is_err());
    }

    #[test]
    fn limit_rule_with_field_is_satisfied_not_presence_checked() {
        // A limit rule names a field (packages) but is not a presence rule:
        // the evaluator (violates_limit) finds count 0 <= 10, so no violation.
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let p = write_config(
            dir.path(),
            r#"
version: "1.0"
name: test
machines:
  local:
    hostname: local
    addr: 127.0.0.1
resources:
  cfg:
    type: file
    machine: local
    path: /etc/app.conf
policies:
  - type: limit
    message: "max pkgs"
    field: packages
    max_count: 10
"#,
        );
        assert!(cmd_invariants(&p, &state, false).is_ok());
    }

    /// One-policy config. `resources` is a YAML mapping body at indent 2,
    /// `policy` is YAML list items at indent 2.
    fn policy_config(policy: &str, resources: &str) -> crate::core::types::ForjarConfig {
        let yaml = format!(
            "version: \"1.0\"\nname: test\nmachines:\n  local:\n    hostname: local\n    addr: 127.0.0.1\nresources:\n{resources}policies:\n{policy}"
        );
        crate::core::parser::parse_config(&yaml).unwrap()
    }

    #[test]
    fn invariant_status_matches_the_evaluator_for_every_rule_type() {
        const FILE: &str = "  cfg:\n    type: file\n    machine: local\n    path: /etc/app.conf\n";
        let with = |extra: &str| format!("{FILE}{extra}");
        let base = "  base:\n    type: file\n    machine: local\n    path: /etc/base.conf\n";
        let dep = "  cfg:\n    type: file\n    machine: local\n    path: /etc/app.conf\n    depends_on: [base]\n";
        // (case, policy, resources, expected violated)
        let cases: Vec<(&str, String, String, bool)> = vec![
            (
                "require owner, owner missing",
                "  - type: require\n    message: m\n    field: owner\n".into(),
                FILE.into(),
                true,
            ),
            (
                "require owner, owner present",
                "  - type: require\n    message: m\n    field: owner\n".into(),
                with("    owner: root\n"),
                false,
            ),
            (
                "require owner, out of tag scope",
                "  - type: require\n    message: m\n    field: owner\n    tag: web\n".into(),
                FILE.into(),
                false,
            ),
            (
                "limit tags min 1, tags missing",
                "  - type: limit\n    message: m\n    field: tags\n    min_count: 1\n".into(),
                FILE.into(),
                true,
            ),
            (
                "limit tags min 1, tags empty",
                "  - type: limit\n    message: m\n    field: tags\n    min_count: 1\n".into(),
                with("    tags: []\n"),
                true,
            ),
            (
                "limit tags min 1, tags present",
                "  - type: limit\n    message: m\n    field: tags\n    min_count: 1\n".into(),
                with("    tags: [web]\n"),
                false,
            ),
            (
                "limit tags max 0, tags present",
                "  - type: limit\n    message: m\n    field: tags\n    max_count: 0\n".into(),
                with("    tags: [web]\n"),
                true,
            ),
            (
                "limit packages max 10, none",
                "  - type: limit\n    message: m\n    field: packages\n    max_count: 10\n".into(),
                FILE.into(),
                false,
            ),
            (
                "limit depends_on min 1, base has none",
                "  - type: limit\n    message: m\n    field: depends_on\n    min_count: 1\n".into(),
                format!("{dep}{base}"),
                true,
            ),
            (
                "deny owner == root, owner root",
                "  - type: deny\n    message: m\n    condition_field: owner\n    condition_value: root\n".into(),
                with("    owner: root\n"),
                true,
            ),
            (
                "deny owner == root, owner missing",
                "  - type: deny\n    message: m\n    condition_field: owner\n    condition_value: root\n".into(),
                FILE.into(),
                false,
            ),
            (
                "assert owner == root, owner root",
                "  - type: assert\n    message: m\n    condition_field: owner\n    condition_value: root\n".into(),
                with("    owner: root\n"),
                false,
            ),
            (
                "assert owner == root, owner missing",
                "  - type: assert\n    message: m\n    condition_field: owner\n    condition_value: root\n".into(),
                FILE.into(),
                true,
            ),
        ];
        for (case, policy, resources, expect) in &cases {
            let config = policy_config(policy, resources);
            let mut invariants = Vec::new();
            collect_policy_invariants(&config, &mut invariants);
            let invariant_violated = invariants
                .iter()
                .any(|i| matches!(i.status, InvariantStatus::Violated));
            let evaluator_violated =
                !crate::core::parser::evaluate_policies_full(&config).violations.is_empty();
            assert_eq!(
                invariant_violated, evaluator_violated,
                "{case}: invariant disagrees with the evaluator"
            );
            assert_eq!(invariant_violated, *expect, "{case}");
        }
    }

    fn owner_root_config(policy: &str) -> String {
        format!(
            r#"
version: "1.0"
name: test
machines:
  local:
    hostname: local
    addr: 127.0.0.1
resources:
  cfg:
    type: file
    machine: local
    path: /etc/app.conf
    owner: root
policies:
  - type: {policy}
    message: "owner rule"
    condition_field: owner
    condition_value: root
"#
        )
    }

    #[test]
    fn deny_owner_root_invariant_is_violated() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let p = write_config(dir.path(), &owner_root_config("deny"));
        assert!(cmd_invariants(&p, &state, false).is_err());
    }

    #[test]
    fn assert_owner_root_invariant_is_satisfied_when_owner_matches() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let p = write_config(dir.path(), &owner_root_config("assert"));
        assert!(cmd_invariants(&p, &state, false).is_ok());
    }

    #[test]
    fn assert_invariant_keeps_its_policy_assert_id() {
        // #1469: an assert rule is labelled policy-assert-, never policy-deny-.
        let config = policy_config(
            "  - type: assert\n    message: m\n    condition_field: owner\n    condition_value: root\n",
            "  cfg:\n    type: file\n    machine: local\n    path: /etc/app.conf\n    owner: root\n",
        );
        let mut invariants = Vec::new();
        collect_policy_invariants(&config, &mut invariants);
        let ids: Vec<&str> = invariants.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["policy-assert-owner"]);
    }

    #[test]
    fn require_with_condition_field_is_not_a_deny_invariant() {
        // The evaluator ignores condition_field for require (violates_require
        // reads only `field`), so an owner == root condition must not report.
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).unwrap();
        let p = write_config(dir.path(), &owner_root_config("require"));
        assert!(cmd_invariants(&p, &state, false).is_ok());
    }
}
