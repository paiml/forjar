//! FJ-1333–FJ-1340: `forjar import <provider> <ref>` — universal store import CLI.
//!
//! Import artifacts from any provider into the content-addressed store:
//! - `forjar import docker ubuntu:24.04`
//! - `forjar import nix nixpkgs#ripgrep`
//! - `forjar import apt nginx=1.24.0`
//! - `forjar import cargo ripgrep --version 14.1.0`
//! - `forjar import tofu ./infra/`
//! - `forjar import apr meta-llama/Llama-3`

use super::commands::StoreImportArgs;
use crate::core::error::ForjarError;
use crate::core::store::provider::{
    all_providers, capture_method, import_command, origin_ref_string, validate_import,
    ImportConfig, ImportProvider, ImportResult,
};
use crate::core::store::provider_exec::{self, ExecutionContext};
use crate::core::types::Machine;
use std::collections::BTreeMap;
use std::path::Path;

/// `forjar store-import`. The class of its error is declared here and not read from the text: that
/// holds the name of the package, so `connection-pool` used to exit 4 and `ripgrep` 1 (#2575).
pub(crate) fn dispatch_store_import(args: &StoreImportArgs) -> Result<(), ForjarError> {
    if args.list_providers {
        return cmd_import_providers(args.json).map_err(ForjarError::other);
    }
    cmd_store_import(
        &args.provider,
        &args.reference,
        args.version.as_deref(),
        &args.store_dir,
        args.json,
    )
}

/// Import an artifact from a provider into the store.
pub(crate) fn cmd_store_import(
    provider: &str,
    reference: &str,
    version: Option<&str>,
    store_dir: &Path,
    json: bool,
) -> Result<(), ForjarError> {
    store_import_with(
        provider,
        reference,
        version,
        store_dir,
        json,
        provider_exec::execute_import,
    )
}

/// [`cmd_store_import`] with the step that runs the provider passed in, so that a test can hand in a
/// stand-in: a real one installs packages and creates containers on the machine that runs the tests.
pub(crate) fn store_import_with(
    provider: &str,
    reference: &str,
    version: Option<&str>,
    store_dir: &Path,
    json: bool,
    run: impl FnOnce(&ImportConfig, &ExecutionContext) -> Result<ImportResult, String>,
) -> Result<(), ForjarError> {
    let import_provider = parse_provider(provider).map_err(ForjarError::other)?;
    let config = ImportConfig {
        provider: import_provider,
        reference: reference.to_string(),
        version: version.map(|v| v.to_string()),
        arch: current_arch(),
        options: BTreeMap::new(),
    };

    let errors = validate_import(&config);
    if !errors.is_empty() {
        return Err(ForjarError::validation(format!(
            "validation errors: {}",
            errors.join("; ")
        )));
    }

    let ctx = ExecutionContext {
        store_dir: store_dir.to_path_buf(),
        staging_dir: std::env::temp_dir().join("forjar-staging"),
        machine: local_machine(),
        timeout_secs: Some(600),
    };

    match run(&config, &ctx) {
        Ok(result) => {
            print_imported(provider, &config, &result, json);
            Ok(())
        }
        Err(e) => {
            print_not_imported(provider, &config, &e, json);
            Err(ForjarError::other(format!(
                "store-import {provider} {reference} failed: {e}"
            )))
        }
    }
}

fn print_json(j: &serde_json::Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(j).unwrap_or_else(|_| "{}".to_string())
    );
}

fn print_imported(provider: &str, config: &ImportConfig, result: &ImportResult, json: bool) {
    let reference = &config.reference;
    if json {
        return print_json(&serde_json::json!({
            "provider": provider,
            "reference": reference,
            "version": config.version,
            "command": import_command(config),
            "origin_ref": origin_ref_string(config),
            "capture_method": capture_method(config.provider),
            "store_hash": result.store_hash,
            "store_path": result.store_path,
            "status": "imported",
        }));
    }
    println!("Store import complete:");
    println!("  Provider: {provider}");
    println!("  Reference: {reference}");
    println!("  Hash: {}", result.store_hash);
    println!("  Path: {}", result.store_path);
}

fn print_not_imported(provider: &str, config: &ImportConfig, error: &str, json: bool) {
    let (cmd, origin) = (import_command(config), origin_ref_string(config));
    if json {
        return print_json(&failed_import_json(
            provider,
            &config.reference,
            &cmd,
            &origin,
            error,
        ));
    }
    println!("Store import failed:");
    println!("  Provider: {provider}");
    println!("  Command: {cmd}");
    println!("  Origin: {origin}");
}

/// What `--json` prints for an import that failed.
pub(super) fn failed_import_json(
    provider: &str,
    reference: &str,
    command: &str,
    origin: &str,
    error: &str,
) -> serde_json::Value {
    serde_json::json!({
        "provider": provider,
        "reference": reference,
        "command": command,
        "origin_ref": origin,
        "status": "failed",
        "error": error,
    })
}

/// List all supported providers.
pub(crate) fn cmd_import_providers(json: bool) -> Result<(), String> {
    let providers = all_providers();

    if json {
        let j: Vec<serde_json::Value> = providers
            .iter()
            .map(|p| {
                let name = provider_name(*p);
                serde_json::json!({
                    "name": name,
                    "capture_method": capture_method(*p),
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&j).unwrap_or_else(|_| "[]".to_string())
        );
    } else {
        println!("Supported import providers:");
        for p in &providers {
            println!("  {:12} — {}", provider_name(*p), capture_method(*p));
        }
    }
    Ok(())
}

pub(super) fn parse_provider(name: &str) -> Result<ImportProvider, String> {
    match name.to_lowercase().as_str() {
        "apt" => Ok(ImportProvider::Apt),
        "cargo" => Ok(ImportProvider::Cargo),
        "uv" | "pip" => Ok(ImportProvider::Uv),
        "nix" => Ok(ImportProvider::Nix),
        "docker" => Ok(ImportProvider::Docker),
        "tofu" | "opentofu" => Ok(ImportProvider::Tofu),
        "terraform" | "tf" => Ok(ImportProvider::Terraform),
        "apr" => Ok(ImportProvider::Apr),
        _ => Err(format!(
            "unknown provider: {name}. Use: apt, cargo, uv, nix, docker, tofu, terraform, apr"
        )),
    }
}

pub(super) fn provider_name(p: ImportProvider) -> &'static str {
    match p {
        ImportProvider::Apt => "apt",
        ImportProvider::Cargo => "cargo",
        ImportProvider::Uv => "uv",
        ImportProvider::Nix => "nix",
        ImportProvider::Docker => "docker",
        ImportProvider::Tofu => "tofu",
        ImportProvider::Terraform => "terraform",
        ImportProvider::Apr => "apr",
    }
}

pub(super) fn current_arch() -> String {
    #[cfg(target_arch = "x86_64")]
    {
        "x86_64".to_string()
    }
    #[cfg(target_arch = "aarch64")]
    {
        "aarch64".to_string()
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        std::env::consts::ARCH.to_string()
    }
}

pub(super) fn local_machine() -> Machine {
    Machine {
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
