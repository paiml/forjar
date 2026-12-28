//! Tests: Import infrastructure.

#![allow(unused_imports)]
use super::helpers::*;
use super::helpers_state::*;
use super::helpers_time::*;
use super::import_cmd::*;
use crate::core::types::ProvenanceEvent;
use crate::core::{codegen, executor, migrate, parser, planner, resolver, secrets, state, types};
use crate::transport;
use crate::tripwire::{anomaly, drift, eventlog, tracer};
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fj065_import_localhost() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("imported.yaml");

        // Import just packages from localhost (most likely to succeed in test env)
        cmd_import(
            "localhost",
            "root",
            Some("test-machine"),
            &output,
            &["packages".to_string()],
            false,
            false,
        )
        .unwrap();

        // Output file should exist and be valid YAML
        assert!(output.exists());
        let content = std::fs::read_to_string(&output).unwrap();
        assert!(content.contains("version: \"1.0\""));
        assert!(content.contains("test-machine"));
        assert!(content.contains("addr: localhost"));
    }

    #[test]
    fn test_fj065_import_generates_valid_config() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("imported.yaml");

        cmd_import(
            "localhost",
            "root",
            Some("local"),
            &output,
            &["packages".to_string()],
            false,
            false,
        )
        .unwrap();

        // The generated YAML should parse as a valid forjar config
        let content = std::fs::read_to_string(&output).unwrap();
        // Parse the YAML (strip comments that aren't YAML-compatible)
        let config: types::ForjarConfig = serde_yaml_ng::from_str(&content).unwrap();
        assert_eq!(config.version, "1.0");
        assert!(config.machines.contains_key("local"));
    }

    #[test]
    fn test_fj065_import_services_scan() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("imported.yaml");

        // Import services from localhost
        cmd_import(
            "localhost",
            "root",
            Some("svc-box"),
            &output,
            &["services".to_string()],
            false,
            false,
        )
        .unwrap();

        let content = std::fs::read_to_string(&output).unwrap();
        assert!(content.contains("version: \"1.0\""));
        assert!(content.contains("svc-box"));
    }

    #[test]
    fn test_fj065_import_users_scan() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("imported.yaml");

        cmd_import(
            "localhost",
            "root",
            Some("user-box"),
            &output,
            &["users".to_string()],
            false,
            false,
        )
        .unwrap();

        let content = std::fs::read_to_string(&output).unwrap();
        assert!(content.contains("version: \"1.0\""));
        assert!(content.contains("user-box"));
    }

    #[test]
    fn test_fj065_import_files_scan() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("imported.yaml");

        cmd_import(
            "localhost",
            "root",
            Some("file-box"),
            &output,
            &["files".to_string()],
            false,
            false,
        )
        .unwrap();

        let content = std::fs::read_to_string(&output).unwrap();
        assert!(content.contains("version: \"1.0\""));
        assert!(content.contains("file-box"));
    }

    #[test]
    fn test_fj065_import_cron_scan() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("imported.yaml");

        cmd_import(
            "localhost",
            "root",
            Some("cron-box"),
            &output,
            &["cron".to_string()],
            false,
            false,
        )
        .unwrap();

        let content = std::fs::read_to_string(&output).unwrap();
        assert!(content.contains("version: \"1.0\""));
        assert!(content.contains("cron-box"));
    }

    #[test]
    fn test_fj065_import_multi_scan() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("imported.yaml");

        cmd_import(
            "localhost",
            "root",
            Some("multi-box"),
            &output,
            &[
                "packages".to_string(),
                "services".to_string(),
                "users".to_string(),
            ],
            false,
            false,
        )
        .unwrap();

        let content = std::fs::read_to_string(&output).unwrap();
        assert!(content.contains("version: \"1.0\""));
        assert!(content.contains("multi-box"));
    }

    #[test]
    fn test_fj065_import_verbose() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("imported.yaml");

        cmd_import(
            "localhost",
            "root",
            Some("verbose-box"),
            &output,
            &["packages".to_string()],
            true, // verbose
            false,
        )
        .unwrap();

        assert!(output.exists());
    }

    #[test]
    fn test_fj065_import_default_name_localhost() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("imported.yaml");

        cmd_import(
            "localhost",
            "root",
            None, // name derived from addr
            &output,
            &["packages".to_string()],
            false,
            false,
        )
        .unwrap();

        let content = std::fs::read_to_string(&output).unwrap();
        assert!(content.contains("localhost"));
    }

    #[test]
    fn test_fj065_import_default_name_ip() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("imported.yaml");

        // Use 127.0.0.1 — name should default to "localhost"
        cmd_import(
            "127.0.0.1",
            "root",
            None,
            &output,
            &["packages".to_string()],
            false,
            false,
        )
        .unwrap();

        let content = std::fs::read_to_string(&output).unwrap();
        assert!(content.contains("localhost"));
    }

    // ── Show command tests ─────────────────────────────────────
}

/// #1408: an imported cron command containing `: ` or ` #` survives the YAML round trip.
#[test]
fn import_cron_command_is_yaml_safe() {
    let command = "echo a: b # c";
    let doc = format!("command: {}\n", cron_command_yaml(command));
    let v: serde_yaml_ng::Value = serde_yaml_ng::from_str(&doc).expect("generated YAML parses");
    assert_eq!(v["command"].as_str(), Some(command));
}

/// #1409: the same file name under two directories must not yield one resource key twice.
#[test]
fn import_file_ids_unique() {
    let paths = vec!["/etc/a/x.conf".to_string(), "/etc/b/x.conf".to_string()];
    let ids = file_resource_ids(&paths);
    assert_eq!(ids, vec!["file-x".to_string(), "file-x-2".to_string()]);
}

/// #1410: a removed package with leftover config files (`rc`) is not imported.
/// A package on hold (`hi`) is installed and is.
#[test]
fn import_packages_keeps_installed_only() {
    let out = "ii  curl\nrc  gone\nhi  jre\n";
    assert_eq!(installed_package_names(out), ["curl", "jre"]);
}

/// #1407: cron fields split on any run of spaces or tabs; the rest is the command.
#[test]
fn import_cron_splits_on_repeated_whitespace() {
    let got = split_cron_line("0  5 * * *\t/usr/bin/backup --all");
    assert_eq!(
        got,
        Some(("0 5 * * *".to_string(), "/usr/bin/backup --all".to_string()))
    );
}

/// #1407: a line with only four fields is refused.
#[test]
fn split_cron_line_refuses_four_fields() {
    assert_eq!(split_cron_line("0 5 * *"), None);
}

#[test]
fn split_cron_line_refuses_empty_line() {
    assert_eq!(split_cron_line(""), None);
}

/// #1407: five fields with no command after them are refused, with or without trailing blanks.
#[test]
fn split_cron_line_refuses_five_fields_without_command() {
    assert_eq!(split_cron_line("0 5 * * *"), None);
    assert_eq!(split_cron_line("0 5 * * *   \t"), None);
}

/// #1407: leading spaces and tabs before the schedule are skipped.
#[test]
fn split_cron_line_skips_leading_blanks() {
    assert_eq!(
        split_cron_line(" \t0 5 * * * /bin/true"),
        Some(("0 5 * * *".to_string(), "/bin/true".to_string()))
    );
}

/// #1407: spacing inside the command is kept as written.
#[test]
fn split_cron_line_keeps_inner_spacing_in_command() {
    assert_eq!(
        split_cron_line("*/5 * * * * echo  a   b"),
        Some(("*/5 * * * *".to_string(), "echo  a   b".to_string()))
    );
}
