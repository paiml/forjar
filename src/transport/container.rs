//! FJ-021: Container execution transport.
//!
//! Executes scripts inside containers via `docker exec -i` or `podman exec -i`.
//! Shares the same mechanism as local/SSH: pipe shell script to bash stdin.

use super::ExecOutput;
use crate::core::types::{ContainerConfig, Machine};
use std::process::{Command, Stdio};

/// Execute a shell script inside a running container.
pub fn exec_container(
    machine: &Machine,
    script: &str,
    pid_slot: Option<&super::ChildPidSlot>,
) -> Result<ExecOutput, String> {
    let config = machine
        .container
        .as_ref()
        .ok_or_else(|| format!("machine '{}' has no container config", machine.hostname))?;

    let container_name = machine.container_name();

    let mut cmd = Command::new(&config.runtime);
    cmd.args(["exec", "-i", &container_name, "bash"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // #165: own process group so a timeout kills the group, not a recycled PID.
    super::configure_process_group(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to exec in container '{container_name}': {e}"))?;
    // FJ-#154: publish PID so a timeout can kill this child.
    super::record_child_pid(pid_slot, &child);

    // FJ-#154: reap the child if stdin write fails (no zombie on early return).
    super::write_stdin_or_reap(&mut child, script)?;

    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait error: {e}"))?;

    Ok(ExecOutput {
        exit_code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    })
}

/// Ensure a container is running for the given machine.
/// For ephemeral containers, creates one from the image.
/// For attached containers (ephemeral=false), verifies the named container exists.
pub fn ensure_container(machine: &Machine) -> Result<(), String> {
    let config = machine
        .container
        .as_ref()
        .ok_or_else(|| format!("machine '{}' has no container config", machine.hostname))?;

    let container_name = machine.container_name();

    // Check if container already exists and is running
    let check = Command::new(&config.runtime)
        .args(["inspect", "-f", "{{.State.Running}}", &container_name])
        .output()
        .map_err(|e| format!("failed to inspect container '{container_name}': {e}"))?;

    if check.status.success() {
        let running = String::from_utf8_lossy(&check.stdout);
        if running.trim() == "true" {
            return Ok(());
        }
    }

    // Container doesn't exist or isn't running — create it
    let image = config.image.as_deref().ok_or_else(|| {
        format!(
            "machine '{}' container has no image (required to create)",
            machine.hostname
        )
    })?;

    let args = run_args(config, &container_name, image)?;

    let run = Command::new(&config.runtime)
        .args(&args)
        .output()
        .map_err(|e| format!("failed to start container '{container_name}': {e}"))?;

    if !run.status.success() {
        return Err(format!(
            "failed to start container '{}': {}",
            container_name,
            String::from_utf8_lossy(&run.stderr).trim()
        ));
    }

    Ok(())
}

/// FJ-021: the `<runtime> run` arguments that create a machine's container.
///
/// Each `cap_add` entry is one `--cap-add=NAME` argument, so a value can never
/// be read as a separate flag. Only capability names are accepted; `ALL` is
/// refused because it is `privileged` by another name.
pub(crate) fn run_args(
    config: &ContainerConfig,
    container_name: &str,
    image: &str,
) -> Result<Vec<String>, String> {
    let mut args: Vec<String> = vec![
        "run".into(),
        "-d".into(),
        "--name".into(),
        container_name.into(),
    ];
    if config.init {
        args.push("--init".into());
    }
    if config.privileged {
        args.push("--privileged".into());
    }
    for cap in &config.cap_add {
        if !is_capability_name(cap) {
            return Err(format!(
                "container cap_add '{cap}' is not a capability name \
                 (use e.g. NET_ADMIN; ALL is refused, set privileged instead)"
            ));
        }
        args.push(format!("--cap-add={cap}"));
    }
    if let Some(gpus) = &config.gpus {
        args.push("--gpus".into());
        args.push(gpus.clone());
    }
    // Device passthrough (AMD ROCm: /dev/kfd, /dev/dri; Intel: /dev/dri)
    for dev in &config.devices {
        args.push("--device".into());
        args.push(dev.clone());
    }
    // Group-add for device access (e.g., video, render for AMD GPUs)
    for grp in &config.group_add {
        args.push("--group-add".into());
        args.push(grp.clone());
    }
    // Environment variables (CUDA_VISIBLE_DEVICES, ROCR_VISIBLE_DEVICES, etc.)
    for (k, v) in &config.env {
        args.push("--env".into());
        args.push(format!("{k}={v}"));
    }
    // Volume mounts (Docker socket, data dirs, etc.)
    for vol in &config.volumes {
        args.push("-v".into());
        args.push(vol.clone());
    }
    args.extend([image.to_string(), "sleep".into(), "infinity".into()]);
    Ok(args)
}

/// An upper-case capability name such as `NET_ADMIN`; never `ALL`.
fn is_capability_name(cap: &str) -> bool {
    !cap.is_empty()
        && cap != "ALL"
        && cap
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// Remove a container (used for ephemeral cleanup).
pub fn cleanup_container(machine: &Machine) -> Result<(), String> {
    let config = machine
        .container
        .as_ref()
        .ok_or_else(|| format!("machine '{}' has no container config", machine.hostname))?;

    let container_name = machine.container_name();

    let rm = Command::new(&config.runtime)
        .args(["rm", "-f", &container_name])
        .output()
        .map_err(|e| format!("failed to remove container '{container_name}': {e}"))?;

    if !rm.status.success() {
        return Err(format!(
            "failed to remove container '{}': {}",
            container_name,
            String::from_utf8_lossy(&rm.stderr).trim()
        ));
    }

    Ok(())
}
