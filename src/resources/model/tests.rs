use super::*;
use crate::core::types::{MachineTarget, ResourceType};
use std::collections::HashMap;

fn make_model_resource(name: &str) -> Resource {
    Resource {
        phony: false,
        resource_type: ResourceType::Model,
        machine: MachineTarget::Single("gpu-box".to_string()),
        state: None,
        depends_on: vec![],
        provider: None,
        packages: vec![],
        version: None,
        path: Some("/models/llama-7b.gguf".to_string()),
        content: None,
        source: Some("TheBloke/Llama-2-7B-GGUF".to_string()),
        target: None,
        owner: Some("noah".to_string()),
        group: None,
        mode: None,
        name: Some(name.to_string()),
        enabled: None,
        restart_on: vec![],
        triggers: vec![],
        fs_type: None,
        options: None,
        uid: None,
        shell: None,
        home: None,
        groups: vec![],
        ssh_authorized_keys: vec![],
        system_user: false,
        schedule: None,
        command: None,
        image: None,
        ports: vec![],
        environment: vec![],
        volumes: vec![],
        restart: None,
        network: None,
        protocol: None,
        port: None,
        action: None,
        from_addr: None,
        recipe: None,
        inputs: HashMap::new(),
        arch: vec![],
        tags: vec![],
        resource_group: None,
        when: None,
        count: None,
        for_each: None,
        chroot_dir: None,
        namespace_uid: None,
        namespace_gid: None,
        seccomp: false,
        netns: false,
        cpuset: None,
        memory_limit: None,
        overlay_lower: None,
        overlay_upper: None,
        overlay_work: None,
        overlay_merged: None,
        format: Some("gguf".to_string()),
        quantization: Some("q4_k_m".to_string()),
        checksum: None,
        cache_dir: Some("/opt/model-cache".to_string()),
        gpu_backend: None,
        driver_version: None,
        cuda_version: None,
        rocm_version: None,
        devices: vec![],
        persistence_mode: None,
        compute_mode: None,
        gpu_memory_limit_mb: None,
        output_artifacts: vec![],
        completion_check: None,
        timeout: None,
        working_dir: None,
        task_mode: None,
        task_inputs: vec![],
        stages: vec![],
        cache: false,
        gpu_device: None,
        restart_delay: None,
        quality_gate: None,
        health_check: None,
        restart_policy: None,
        pre_apply: None,
        post_apply: None,
        lifecycle: None,
        store: false,
        sudo: false,
        script: None,
        gather: vec![],
        scatter: vec![],
        build_machine: None,
        repo: None,
        tag: None,
        asset_pattern: None,
        binary: None,
        install_dir: None,
        overlay_ip: None,
        overlay_iface: None,
        overlay_hosts: None,
        overlay_firewall: None,
        ..Default::default()
    }
}

#[test]
fn test_fj240_check_model_present() {
    let r = make_model_resource("llama-7b");
    let script = check_script(&r);
    assert!(script.contains("/models/llama-7b.gguf"));
    assert!(script.contains("exists:llama-7b") || script.contains("missing:llama-7b"));
}

#[test]
fn test_fj240_check_model_with_checksum() {
    let mut r = make_model_resource("llama-7b");
    r.checksum = Some("abc123def456".to_string());
    let script = check_script(&r);
    assert!(script.contains("b3sum"));
    assert!(script.contains("abc123def456"));
    assert!(script.contains("match:llama-7b"));
    assert!(script.contains("mismatch:llama-7b"));
}

#[test]
fn test_fj240_check_model_absent() {
    let mut r = make_model_resource("old-model");
    r.state = Some("absent".to_string());
    let script = check_script(&r);
    assert!(script.contains("absent:old-model"));
}

#[test]
fn test_fj240_apply_model_download_hf() {
    let r = make_model_resource("llama-7b");
    let script = apply_script(&r);
    assert!(script.contains("set -euo pipefail"));
    assert!(script.contains("mkdir -p '/opt/model-cache'"));
    assert!(script.contains("apr pull"));
    assert!(script.contains("TheBloke/Llama-2-7B-GGUF"));
    assert!(script.contains("chown 'noah'"));
    assert!(script.contains("downloaded:llama-7b"));
}

/// PMAT-042: apr pull output parsing — extract cached path from `Path:` line
#[test]
fn test_pmat042_apr_pull_parses_path_from_output() {
    let r = make_model_resource("llama-7b");
    let script = apply_script(&r);
    // Must capture apr pull output and grep for "Path:" to find cached file
    assert!(
        script.contains("Path:"),
        "apr pull branch must parse Path: from apr pull output"
    );
    // Must NOT use `apr cache dir` (doesn't exist)
    assert!(
        !script.contains("apr cache dir"),
        "must not call non-existent 'apr cache dir' subcommand"
    );
}

/// PMAT-042: apr pull must create symlink from parsed path
#[test]
fn test_pmat042_apr_pull_symlinks_from_parsed_path() {
    let r = make_model_resource("llama-7b");
    let script = apply_script(&r);
    // Must symlink the parsed path to the target
    assert!(
        script.contains("ln -sf"),
        "apr pull branch must symlink cached file to target path"
    );
}

/// PMAT-042: apr pull output may contain ANSI escape codes — must strip them
#[test]
fn test_pmat042_apr_pull_strips_ansi_codes() {
    let r = make_model_resource("llama-7b");
    let script = apply_script(&r);
    assert!(
        script.contains("\\x1b"),
        "must strip ANSI escape codes from apr pull output: {script}"
    );
}

#[test]
fn test_fj240_apply_model_download_url() {
    let mut r = make_model_resource("mistral");
    r.source = Some("https://example.com/model.gguf".to_string());
    let script = apply_script(&r);
    assert!(script.contains("curl -fSL"));
    assert!(script.contains("https://example.com/model.gguf"));
}

#[test]
fn test_fj240_apply_model_local_copy() {
    let mut r = make_model_resource("local-model");
    r.source = Some("/shared/models/llama.gguf".to_string());
    let script = apply_script(&r);
    assert!(script.contains("cp '/shared/models/llama.gguf'"));
}

#[test]
fn test_fj240_apply_model_absent() {
    let mut r = make_model_resource("old");
    r.state = Some("absent".to_string());
    let script = apply_script(&r);
    assert!(script.contains("rm -f"));
    assert!(script.contains("removed:old"));
}

#[test]
fn test_fj240_apply_model_checksum_verification() {
    let mut r = make_model_resource("verified");
    r.checksum = Some("deadbeef".to_string());
    let script = apply_script(&r);
    assert!(script.contains("b3sum"));
    assert!(script.contains("deadbeef"));
    assert!(script.contains("CHECKSUM MISMATCH"));
}

#[test]
fn test_fj240_state_query() {
    let r = make_model_resource("llama-7b");
    let script = state_query_script(&r);
    assert!(script.contains("/models/llama-7b.gguf"));
    assert!(script.contains("b3sum"));
    assert!(script.contains("model=llama-7b"));
    assert!(script.contains("model=MISSING"));
}

#[test]
fn test_fj240_model_yaml_parsing() {
    let yaml = r#"
version: "1.0"
name: model-test
machines:
  gpu:
    hostname: gpu
    addr: 10.0.0.1
resources:
  llama:
    type: model
    machine: gpu
    name: llama-7b
    source: "TheBloke/Llama-2-7B-GGUF"
    path: /models/llama-7b.gguf
    format: gguf
    quantization: q4_k_m
    checksum: "abc123"
    cache_dir: /opt/cache
    owner: noah
"#;
    let config: crate::core::types::ForjarConfig = serde_yaml_ng::from_str(yaml).unwrap();
    let r = &config.resources["llama"];
    assert_eq!(r.resource_type, ResourceType::Model);
    assert_eq!(r.name.as_deref(), Some("llama-7b"));
    assert_eq!(r.format.as_deref(), Some("gguf"));
    assert_eq!(r.quantization.as_deref(), Some("q4_k_m"));
    assert_eq!(r.checksum.as_deref(), Some("abc123"));
    assert_eq!(r.cache_dir.as_deref(), Some("/opt/cache"));
}

// ── FJ-154: shell-injection hardening ─────────────────────────

#[test]
fn fj154_model_path_injection_neutralized() {
    let mut r = make_model_resource("m");
    r.path = Some("/models/x';reboot;'".to_string());
    r.state = Some("absent".to_string());
    let script = apply_script(&r);
    assert!(script.contains("'\"'\"'"), "{script}");
    assert!(!script.contains("rm -f '/models/x';reboot"), "{script}");
}

#[test]
fn fj154_model_owner_and_cache_dir_quoted() {
    let mut r = make_model_resource("m");
    r.source = Some("https://example.com/m.gguf".to_string());
    r.owner = Some("u';id;'".to_string());
    r.cache_dir = Some("/cache".to_string());
    let script = apply_script(&r);
    assert!(script.contains("'\"'\"'"), "{script}");
    assert!(script.contains("mkdir -p '/cache'"), "{script}");
}

#[test]
fn fj154_model_checksum_quoted() {
    let mut r = make_model_resource("m");
    r.source = Some("https://example.com/m.gguf".to_string());
    r.checksum = Some("deadbeef';id;'".to_string());
    let script = apply_script(&r);
    assert!(script.contains("'\"'\"'"), "{script}");
    assert!(!script.contains("!= 'deadbeef';id"), "{script}");
}

#[test]
fn fj154_model_url_source_quoted() {
    let mut r = make_model_resource("m");
    r.source = Some("https://evil/$(id).gguf".to_string());
    let script = apply_script(&r);
    // $(id) stays literal inside the single-quoted curl argument.
    assert!(
        script.contains("curl -fSL -o '/models/llama-7b.gguf' 'https://evil/$(id).gguf'"),
        "{script}"
    );
}

#[test]
fn fj154_model_benign_unchanged() {
    let r = make_model_resource("llama-7b");
    let script = apply_script(&r);
    assert!(script.contains("mkdir -p '/opt/model-cache'"));
    assert!(script.contains("chown 'noah'"));
    assert!(script.contains("downloaded:llama-7b"));
    assert!(state_query_script(&r).contains("model=llama-7b"));
}
