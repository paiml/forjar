//! GPU resource handler tests.

use super::gpu::*;
use crate::core::types::{MachineTarget, Resource, ResourceType};
use std::collections::HashMap;

pub(super) fn make_gpu_resource(name: &str) -> Resource {
    Resource {
        phony: false,
        resource_type: ResourceType::Gpu,
        machine: MachineTarget::Single("gpu-box".to_string()),
        state: None,
        depends_on: vec![],
        provider: None,
        packages: vec![],
        version: None,
        path: None,
        content: None,
        source: None,
        target: None,
        owner: None,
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
        format: None,
        quantization: None,
        checksum: None,
        cache_dir: None,
        gpu_backend: None,
        driver_version: Some("535".to_string()),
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
fn test_fj241_check_gpu_present() {
    let r = make_gpu_resource("gpu0");
    let script = check_script(&r);
    assert!(script.contains("nvidia-smi"));
    // FJ-1009: check reports match when nvidia-smi works, regardless of version
    assert!(script.contains("match:gpu0"));
}

#[test]
fn test_fj241_check_gpu_absent() {
    let mut r = make_gpu_resource("gpu0");
    r.state = Some("absent".to_string());
    let script = check_script(&r);
    assert!(script.contains("absent:gpu0"));
}

#[test]
fn test_fj241_apply_gpu_install() {
    let r = make_gpu_resource("gpu0");
    let script = apply_script(&r);
    assert!(script.contains("set -euo pipefail"));
    // FJ-1009: when nvidia-smi works, prints NOTICE instead of apt-get install
    assert!(script.contains("NOTICE: requested driver 535"));
    assert!(script.contains("installed:gpu0"));
}

#[test]
fn test_fj241_apply_gpu_absent() {
    let mut r = make_gpu_resource("gpu0");
    r.state = Some("absent".to_string());
    let script = apply_script(&r);
    assert!(script.contains("removed:gpu0"));
}

#[test]
fn test_fj241_state_query() {
    let r = make_gpu_resource("gpu0");
    let script = state_query_script(&r);
    assert!(script.contains("nvidia-smi"));
    assert!(script.contains("gpu=gpu0"));
    assert!(script.contains("gpu=MISSING"));
}

#[test]
fn test_fj241_apply_with_cuda() {
    let mut r = make_gpu_resource("gpu0");
    r.cuda_version = Some("12.3".to_string());
    let script = apply_script(&r);
    assert!(script.contains("cuda-toolkit-12-3"));
}

#[test]
fn test_fj241_apply_persistence_mode() {
    let r = make_gpu_resource("gpu0");
    let script = apply_script(&r);
    assert!(script.contains("nvidia-persistenced"));
}

#[test]
fn test_fj241_apply_compute_mode() {
    let mut r = make_gpu_resource("gpu0");
    r.compute_mode = Some("exclusive_process".to_string());
    let script = apply_script(&r);
    assert!(script.contains("nvidia-smi -c 3"));
}

#[test]
fn gpu_exclusive_process_sets_mode_3() {
    // nvidia-smi: 1 is EXCLUSIVE_THREAD (deprecated); 3 is EXCLUSIVE_PROCESS.
    let mut r = make_gpu_resource("gpu0");
    r.compute_mode = Some("exclusive_process".to_string());
    let script = apply_script(&r);
    assert!(script.contains("nvidia-smi -c 3"));
    assert!(!script.contains("nvidia-smi -c 1"));
}

#[test]
fn test_fj241_check_no_driver_version() {
    // FJ-1009: check_script always reports match/missing regardless of driver_version
    let mut r = make_gpu_resource("gpu0");
    r.driver_version = None;
    let script = check_script(&r);
    assert!(script.contains("match:gpu0"));
    assert!(script.contains("missing:gpu0"));
    assert!(!script.contains("535"));
}

#[test]
fn test_fj241_gpu_yaml_parsing() {
    let yaml = r#"
version: "1.0"
name: gpu-test
machines:
  gpu:
    hostname: gpu
    addr: 10.0.0.1
resources:
  nvidia:
    type: gpu
    machine: gpu
    name: gpu0
    driver_version: "535"
    cuda_version: "12.3"
    persistence_mode: true
    compute_mode: exclusive_process
    devices: [0, 1]
"#;
    let config: crate::core::types::ForjarConfig = serde_yaml_ng::from_str(yaml).unwrap();
    let r = &config.resources["nvidia"];
    assert_eq!(r.resource_type, ResourceType::Gpu);
    assert_eq!(r.driver_version.as_deref(), Some("535"));
    assert_eq!(r.cuda_version.as_deref(), Some("12.3"));
    assert_eq!(r.persistence_mode, Some(true));
    assert_eq!(r.compute_mode.as_deref(), Some("exclusive_process"));
    assert_eq!(r.devices, vec![0, 1]);
}
