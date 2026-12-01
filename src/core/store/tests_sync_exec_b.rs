//! Tests for FJ-1362: Store diff/sync execution (part 2: sync_exec helpers and store scan).

use super::meta::StoreMeta;
use super::store_diff::{build_sync_plan, upstream_check_command, DiffResult};
use super::sync_exec::{diff_all_entries, DiffExecResult};
use super::tests_sync_exec::meta_with_provenance;

// ===== sync_exec helper function tests =====

use super::provider::ImportProvider;
use super::sync_exec::{parse_provider, tempdir_for_reimport};

#[test]
fn parse_provider_all_valid() {
    assert!(matches!(parse_provider("apt"), Ok(ImportProvider::Apt)));
    assert!(matches!(parse_provider("cargo"), Ok(ImportProvider::Cargo)));
    assert!(matches!(parse_provider("uv"), Ok(ImportProvider::Uv)));
    assert!(matches!(parse_provider("nix"), Ok(ImportProvider::Nix)));
    assert!(matches!(
        parse_provider("docker"),
        Ok(ImportProvider::Docker)
    ));
    assert!(matches!(parse_provider("tofu"), Ok(ImportProvider::Tofu)));
    assert!(matches!(
        parse_provider("terraform"),
        Ok(ImportProvider::Terraform)
    ));
    assert!(matches!(parse_provider("apr"), Ok(ImportProvider::Apr)));
}

#[test]
fn parse_provider_unknown_returns_error() {
    let result = parse_provider("pip");
    assert!(result.is_err());
    assert!(result.unwrap_err().contains("unknown provider"));
}

#[test]
fn parse_provider_empty_returns_error() {
    assert!(parse_provider("").is_err());
}

#[test]
fn tempdir_for_reimport_strips_prefix() {
    let path = tempdir_for_reimport("blake3:abcdef1234567890");
    assert!(path.to_str().unwrap().contains("abcdef1234567890"));
    assert!(!path.to_str().unwrap().contains("blake3:"));
}

#[test]
fn tempdir_for_reimport_raw_hash() {
    let path = tempdir_for_reimport("rawvalue123456789");
    assert!(path.to_str().unwrap().contains("rawvalue12345678"));
}

#[test]
fn tempdir_for_reimport_short_hash() {
    let path = tempdir_for_reimport("blake3:abc");
    assert!(path.to_str().unwrap().contains("abc"));
}

#[test]
fn diff_exec_result_with_no_upstream() {
    let diff = DiffResult {
        store_hash: "blake3:aaa".to_string(),
        upstream_changed: false,
        local_origin_hash: Some("blake3:old".to_string()),
        upstream_hash: None,
        provider: "apt".to_string(),
        origin_ref: Some("curl".to_string()),
        derivation_chain_depth: 0,
    };
    let result = DiffExecResult {
        diff,
        upstream_command: None,
        upstream_output: None,
    };
    assert!(!result.diff.upstream_changed);
    assert!(result.upstream_command.is_none());
    assert!(result.upstream_output.is_none());
}

#[test]
fn upstream_check_command_for_uv_returns_none() {
    // uv is not a diffable provider in store_diff
    let meta = meta_with_provenance("aaa", "uv", "requests", "hash");
    assert!(upstream_check_command(&meta).is_none());
}

#[test]
fn upstream_check_command_for_tofu() {
    let meta = meta_with_provenance("aaa", "tofu", "./infra", "hash");
    let cmd = upstream_check_command(&meta).unwrap();
    assert!(cmd.contains("tofu plan"));
}

#[test]
fn upstream_check_command_for_apr() {
    let meta = meta_with_provenance("aaa", "apr", "mistral-7b", "hash");
    let cmd = upstream_check_command(&meta).unwrap();
    assert!(cmd.contains("apr info"));
}

#[test]
fn build_sync_plan_empty_input() {
    let entries: Vec<(StoreMeta, Option<String>)> = vec![];
    let plan = build_sync_plan(&entries);
    assert_eq!(plan.total_steps, 0);
    assert!(plan.re_imports.is_empty());
    assert!(plan.derivation_replays.is_empty());
}

// ── Individual parse_provider arm tests ────────────────────────

#[test]
fn parse_provider_apt() {
    assert_eq!(parse_provider("apt").unwrap(), ImportProvider::Apt);
}

#[test]
fn parse_provider_cargo() {
    assert_eq!(parse_provider("cargo").unwrap(), ImportProvider::Cargo);
}

#[test]
fn parse_provider_uv() {
    assert_eq!(parse_provider("uv").unwrap(), ImportProvider::Uv);
}

#[test]
fn parse_provider_nix() {
    assert_eq!(parse_provider("nix").unwrap(), ImportProvider::Nix);
}

#[test]
fn parse_provider_docker() {
    assert_eq!(parse_provider("docker").unwrap(), ImportProvider::Docker);
}

#[test]
fn parse_provider_tofu() {
    assert_eq!(parse_provider("tofu").unwrap(), ImportProvider::Tofu);
}

#[test]
fn parse_provider_terraform() {
    assert_eq!(
        parse_provider("terraform").unwrap(),
        ImportProvider::Terraform
    );
}

#[test]
fn parse_provider_apr() {
    assert_eq!(parse_provider("apr").unwrap(), ImportProvider::Apr);
}

#[test]
fn parse_provider_other_error() {
    let err = parse_provider("brew").unwrap_err();
    assert!(err.contains("unknown provider: brew"));
}

// ── diff_all_entries: store scan (#1340) ─────────────────────────────────────

fn scan_machine() -> crate::core::types::Machine {
    crate::core::types::Machine {
        hostname: "localhost".to_string(),
        addr: "127.0.0.1".to_string(),
        user: "root".to_string(),
        arch: std::env::consts::ARCH.to_string(),
        ssh_key: None,
        roles: Vec::new(),
        transport: None,
        container: None,
        pepita: None,
        cost: 0,
        allowed_operators: vec![],
    }
}

/// Write a store entry whose meta carries diffable provenance. The provider is
/// unknown, so `upstream_check_command` is None and the diff runs no command.
fn write_diffable_entry(dir: &std::path::Path, name: &str) {
    let entry = dir.join(name);
    std::fs::create_dir_all(&entry).unwrap();
    let meta = meta_with_provenance("aa", "bogus", "ref", "origin");
    std::fs::write(
        entry.join("meta.yaml"),
        serde_yaml_ng::to_string(&meta).unwrap(),
    )
    .unwrap();
}

#[test]
fn diff_all_entries_missing_dir_is_error() {
    let dir = tempfile::TempDir::new().unwrap();
    let missing = dir.path().join("no-such-store");
    let err = diff_all_entries(&missing, &scan_machine(), Some(1)).expect_err("missing dir");
    assert!(err.starts_with("read store dir"), "got: {err}");
}

#[test]
fn diff_all_entries_empty_dir_is_empty() {
    let dir = tempfile::TempDir::new().unwrap();
    let results = diff_all_entries(dir.path(), &scan_machine(), Some(1)).expect("Ok");
    assert!(results.is_empty());
}

#[test]
fn diff_all_entries_skips_dot_dirs_and_files() {
    let dir = tempfile::TempDir::new().unwrap();
    // A visible entry with provenance is diffed: this proves the fixture is live.
    write_diffable_entry(dir.path(), "visible");
    // The same provenance under a dot-directory must be skipped.
    write_diffable_entry(dir.path(), ".hidden");
    // A plain file at the top level is not an entry.
    std::fs::write(dir.path().join("stray.txt"), b"not an entry").unwrap();

    let results = diff_all_entries(dir.path(), &scan_machine(), Some(1)).expect("Ok");
    assert_eq!(results.len(), 1, "only the visible entry is diffed");
}
