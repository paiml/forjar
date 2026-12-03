//! FJ-1005 ROCm backend tests, split from tests_gpu.rs to stay under the 500-line limit.

use super::gpu::*;
use super::tests_gpu::make_gpu_resource;
use crate::core::types::ResourceType;

#[test]
fn test_fj1005_check_rocm_present() {
    let mut r = make_gpu_resource("gpu0");
    r.gpu_backend = Some("rocm".to_string());
    r.driver_version = Some("6.3".to_string());
    let script = check_script(&r);
    assert!(script.contains("/sys/module/amdgpu/version"));
    assert!(script.contains("6.3"));
    assert!(script.contains("match:gpu0"));
    // FJ-1125: verify in-tree fallback path exists
    assert!(script.contains("kernel-$(uname -r)"));
    assert!(script.contains("/sys/module/amdgpu"));
}

#[test]
fn test_fj1005_check_rocm_no_version() {
    let mut r = make_gpu_resource("gpu0");
    r.gpu_backend = Some("rocm".to_string());
    r.driver_version = None;
    let script = check_script(&r);
    assert!(script.contains("rocminfo"));
    assert!(script.contains("exists:gpu0"));
    assert!(script.contains("missing:gpu0"));
    // FJ-1125: accepts /sys/module/amdgpu as presence signal
    assert!(script.contains("/sys/module/amdgpu"));
}

#[test]
fn test_fj1005_check_rocm_absent() {
    let mut r = make_gpu_resource("gpu0");
    r.gpu_backend = Some("rocm".to_string());
    r.state = Some("absent".to_string());
    let script = check_script(&r);
    assert!(script.contains("/sys/module/amdgpu"));
    assert!(script.contains("absent:gpu0"));
}

#[test]
fn test_fj1005_apply_rocm_install() {
    let mut r = make_gpu_resource("gpu0");
    r.gpu_backend = Some("rocm".to_string());
    r.driver_version = None;
    let script = apply_script(&r);
    assert!(script.contains("amdgpu-dkms"));
    assert!(script.contains("rocm-hip-runtime"));
    assert!(script.contains("installed:gpu0"));
}

#[test]
fn test_fj1005_apply_rocm_with_version() {
    let mut r = make_gpu_resource("gpu0");
    r.gpu_backend = Some("rocm".to_string());
    r.rocm_version = Some("6.0".to_string());
    let script = apply_script(&r);
    assert!(script.contains("amdgpu-dkms"));
    assert!(script.contains("rocm-dev=6.0"));
}

#[test]
fn test_fj1005_apply_rocm_absent() {
    let mut r = make_gpu_resource("gpu0");
    r.gpu_backend = Some("rocm".to_string());
    r.state = Some("absent".to_string());
    let script = apply_script(&r);
    assert!(script.contains("apt-get remove"));
    assert!(script.contains("amdgpu-dkms"));
    assert!(script.contains("removed:gpu0"));
}

#[test]
fn test_fj1005_state_query_rocm() {
    let mut r = make_gpu_resource("gpu0");
    r.gpu_backend = Some("rocm".to_string());
    let script = state_query_script(&r);
    assert!(script.contains("rocminfo"));
    assert!(script.contains("gpu=gpu0"));
    assert!(script.contains("amdgpu/version"));
    // FJ-1125: falls back to kernel version instead of "unknown"
    assert!(script.contains("kernel-$(uname -r)"));
    assert!(!script.contains("echo unknown"));
}

// ── FJ-1125: In-tree driver fallback tests ──

#[test]
fn test_fj1125_check_rocm_version_fallback_chain() {
    let mut r = make_gpu_resource("gpu0");
    r.gpu_backend = Some("rocm".to_string());
    r.driver_version = Some("kernel-6.8.0-101-generic".to_string());
    let script = check_script(&r);
    // DKMS path tried first
    assert!(script.contains("if [ -f /sys/module/amdgpu/version ]"));
    // In-tree fallback: module dir exists but no version file
    assert!(script.contains("elif [ -e /sys/module/amdgpu ]"));
    assert!(script.contains("kernel-$(uname -r)"));
    // Missing path: no module at all
    // FJ-2720: an absent driver is DIVERGENCE. This previously exited 0, which
    // `forjar check` read as "converged" for a machine with no GPU at all.
    assert!(script.contains("echo 'missing:gpu0'; exit 1"), "{script}");
    // Version comparison
    assert!(script.contains("kernel-6.8.0-101-generic"));
    assert!(script.contains("match:gpu0"));
    assert!(script.contains("mismatch:gpu0"));
}

#[test]
fn test_fj1125_check_rocm_no_version_accepts_module_dir() {
    let mut r = make_gpu_resource("gpu0");
    r.gpu_backend = Some("rocm".to_string());
    r.driver_version = None;
    let script = check_script(&r);
    // Both rocminfo and /sys/module/amdgpu accepted as presence signals
    assert!(script.contains("command -v rocminfo"));
    assert!(script.contains("[ -e /sys/module/amdgpu ]"));
    assert!(script.contains("exists:gpu0"));
}

#[test]
fn test_fj1125_state_query_rocm_kernel_fallback() {
    let mut r = make_gpu_resource("gpu0");
    r.gpu_backend = Some("rocm".to_string());
    let script = state_query_script(&r);
    // Falls back to kernel version, never outputs "unknown"
    assert!(script
        .contains("cat /sys/module/amdgpu/version 2>/dev/null || echo \"kernel-$(uname -r)\""));
    assert!(!script.contains("echo unknown"));
}

// ── PMAT-036: GPU apply_script idempotency ──

#[test]
fn test_pmat036_apply_nvidia_skips_install_when_driver_present() {
    // FJ-1009: apply_script checks nvidia-smi first. If present, prints
    // NOTICE on version mismatch instead of trying apt-get install.
    // apt-get install only runs in the else branch (nvidia-smi missing).
    let r = make_gpu_resource("gpu0");
    let script = apply_script(&r);
    // Must check nvidia-smi BEFORE running apt-get install
    let smi_pos = script
        .find("nvidia-smi")
        .expect("apply must check nvidia-smi");
    let apt_pos = script
        .find("apt-get install")
        .expect("apply must have apt-get install fallback");
    assert!(
        smi_pos < apt_pos,
        "nvidia-smi check must come before apt-get install"
    );
    // When nvidia-smi exists, version mismatch prints NOTICE (not install)
    assert!(
        script.contains("NOTICE: requested driver"),
        "version mismatch must print NOTICE, not install"
    );
}

#[test]
fn test_pmat036_apply_nvidia_no_version_skips_when_exists() {
    // With no driver_version specified, apply_script should skip install
    // if nvidia-smi is available (driver already present via any method).
    let mut r = make_gpu_resource("gpu0");
    r.driver_version = None;
    let script = apply_script(&r);
    // Must guard install behind a nvidia-smi presence check
    assert!(
        script.contains("command -v nvidia-smi"),
        "must check for existing driver before installing"
    );
    // The nvidia-smi check must come before any apt-get install
    let smi_pos = script.find("command -v nvidia-smi").unwrap();
    let apt_pos = script.find("apt-get install").unwrap();
    assert!(
        smi_pos < apt_pos,
        "nvidia-smi check must come before apt-get install"
    );
}

#[test]
fn test_pmat036_check_nvidia_version_prefix_match() {
    // FJ-1009: check_script accepts any working nvidia-smi as match,
    // regardless of requested driver version. Version mismatches are
    // handled in apply_script via NOTICE.
    let mut r = make_gpu_resource("gpu0");
    r.driver_version = Some("550".to_string());
    let script = check_script(&r);
    assert!(script.contains("nvidia-smi"), "must check nvidia-smi");
    assert!(script.contains("match:gpu0"), "working driver = match");
}

// ── FJ-1005: CPU backend tests ──

#[test]
fn test_fj1005_cpu_backend_check() {
    let mut r = make_gpu_resource("gpu0");
    r.gpu_backend = Some("cpu".to_string());
    let script = check_script(&r);
    // FJ-2720: the verdict now lives in the exit code, so the marker is wrapped
    // in the divergence-flag scaffold rather than being the whole script.
    assert!(script.contains("match:gpu0"), "{script}");
    assert!(script.contains("exit \"$__fj_diverged\""), "{script}");
}

#[test]
fn test_fj1005_cpu_backend_apply() {
    let mut r = make_gpu_resource("gpu0");
    r.gpu_backend = Some("cpu".to_string());
    let script = apply_script(&r);
    assert_eq!(script, "echo 'installed:gpu0'");
}

#[test]
fn test_fj1005_cpu_backend_state_query() {
    let mut r = make_gpu_resource("gpu0");
    r.gpu_backend = Some("cpu".to_string());
    let script = state_query_script(&r);
    assert_eq!(script, "echo 'gpu=gpu0:cpu-only'");
}

// ── FJ-1005: Default backend + YAML parsing ──

#[test]
fn test_fj1005_default_backend_is_nvidia() {
    let r = make_gpu_resource("gpu0");
    assert!(r.gpu_backend.is_none());
    // Default behavior should be nvidia
    let script = check_script(&r);
    assert!(script.contains("nvidia-smi"));
}

#[test]
fn test_fj1005_gpu_backend_yaml_parsing() {
    let yaml = r#"
version: "1.0"
name: gpu-test
machines:
  amd:
    hostname: amd
    addr: 10.0.0.2
resources:
  radeon:
    type: gpu
    machine: amd
    name: gpu0
    gpu_backend: rocm
    driver_version: "6.3"
    rocm_version: "6.0"
"#;
    let config: crate::core::types::ForjarConfig = serde_yaml_ng::from_str(yaml).unwrap();
    let r = &config.resources["radeon"];
    assert_eq!(r.resource_type, ResourceType::Gpu);
    assert_eq!(r.gpu_backend.as_deref(), Some("rocm"));
    assert_eq!(r.driver_version.as_deref(), Some("6.3"));
    assert_eq!(r.rocm_version.as_deref(), Some("6.0"));
}

/// #1440: both `state: absent` removal scripts define SUDO before `$SUDO` is used.
#[test]
fn gpu_absent_script_defines_sudo_before_use() {
    for backend in ["nvidia", "rocm"] {
        let mut r = make_gpu_resource("gpu0");
        r.state = Some("absent".to_string());
        r.gpu_backend = Some(backend.to_string());
        let s = apply_script(&r);
        let use_at = s
            .find("$SUDO apt-get remove")
            .unwrap_or_else(|| panic!("{backend}: {s}"));
        let def_at = s
            .find("SUDO=\"\"")
            .unwrap_or_else(|| panic!("{backend}: {s}"));
        assert!(def_at < use_at, "{backend}: SUDO used before defined:\n{s}");
    }
}
