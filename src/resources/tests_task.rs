//! Tests for task resource handler — batch, pipeline, service, dispatch modes.

use super::task::*;
use crate::core::types::{MachineTarget, Resource, ResourceType, TaskMode};

pub(super) fn make_task_resource(cmd: &str) -> Resource {
    Resource {
        resource_type: ResourceType::Task,
        machine: MachineTarget::Single("worker".to_string()),
        command: Some(cmd.to_string()),
        ..Default::default()
    }
}

#[test]
fn test_check_no_completion_check_no_artifacts() {
    let r = make_task_resource("echo hello");
    let script = check_script(&r);
    // FJ-2720: a task with no completion evidence must FAIL its check. It used
    // to be exactly `echo 'task=pending'`, which exits 0 — so `forjar check`
    // reported every unrun task as converged.
    assert!(script.contains("task=pending"), "{script}");
    let code = std::process::Command::new("sh")
        .arg("-c")
        .arg(&script)
        .status()
        .unwrap()
        .code()
        .unwrap_or(-1);
    assert_ne!(code, 0, "no completion evidence must not report success");
}

#[test]
fn test_check_with_completion_check() {
    let mut r = make_task_resource("train model");
    r.completion_check = Some("test -f model.bin".to_string());
    let script = check_script(&r);
    assert!(script.contains("test -f model.bin"));
    assert!(script.contains("task=completed"));
    assert!(script.contains("task=pending"));
}

#[test]
fn test_check_with_output_artifacts() {
    let mut r = make_task_resource("build");
    r.output_artifacts = vec!["out/model.bin".to_string(), "out/vocab.json".to_string()];
    let script = check_script(&r);
    assert!(script.contains("[ -e 'out/model.bin' ]"));
    assert!(script.contains("[ -e 'out/vocab.json' ]"));
    assert!(script.contains("task=completed"));
}

#[test]
fn test_apply_basic() {
    let r = make_task_resource("apr train apply config.yaml");
    let script = apply_script(&r);
    assert!(script.contains("set -euo pipefail"));
    assert!(script.contains("apr train apply config.yaml"));
}

#[test]
fn test_apply_with_working_dir() {
    let mut r = make_task_resource("make build");
    r.working_dir = Some("/opt/project".to_string());
    let script = apply_script(&r);
    assert!(script.contains("cd '/opt/project'"));
    assert!(script.contains("make build"));
}

#[test]
fn test_apply_with_timeout() {
    let mut r = make_task_resource("long-running-train");
    r.timeout = Some(3600);
    let script = apply_script(&r);
    assert!(script.contains("timeout 3600 bash /dev/fd/3 3<<'FORJAR_TIMEOUT'"));
    assert!(script.contains("long-running-train"));
    assert!(script.contains("FORJAR_TIMEOUT"));
}

#[test]
fn test_apply_with_timeout_multiline() {
    let mut r = make_task_resource("git pull\ncargo build");
    r.timeout = Some(300);
    r.working_dir = Some("/opt/project".to_string());
    let script = apply_script(&r);
    assert!(script.contains("timeout 300 bash /dev/fd/3 3<<'FORJAR_TIMEOUT'"));
    assert!(script.contains("git pull\ncargo build"));
    assert!(script.contains("cd '/opt/project'"));
}

#[test]
fn test_apply_with_timeout_quoting() {
    let mut r = make_task_resource("echo 'hello world'");
    r.timeout = Some(60);
    let script = apply_script(&r);
    assert!(script.contains("echo 'hello world'"));
    assert!(script.contains("timeout 60 bash /dev/fd/3 3<<'FORJAR_TIMEOUT'"));
}

#[test]
fn test_state_query_with_artifacts() {
    let mut r = make_task_resource("train");
    r.output_artifacts = vec!["model.bin".to_string()];
    let script = state_query_script(&r);
    assert!(script.contains("b3sum 'model.bin'"));
    assert!(script.contains("missing:model.bin"));
}

#[test]
fn test_state_query_no_artifacts() {
    // This asserted `script.contains("command=echo hello")` — i.e. it required
    // the observable to be an ECHO OF THE DECLARATION, which is precisely
    // forjar#279. No correct fix could have passed it.
    //
    // A task with no artifacts and no completion_check genuinely has nothing to
    // observe; the observable now says that instead of restating the config.
    let r = make_task_resource("echo hello");
    let script = state_query_script(&r);
    assert!(script.contains("unobservable:no-completion-check"));
    assert!(
        !script.contains("command=echo hello"),
        "the observable must not be a function of the declaration:\n{script}"
    );
}

#[test]
fn test_apply_no_command_defaults_to_true() {
    let mut r = make_task_resource("placeholder");
    r.command = None;
    let script = apply_script(&r);
    assert!(script.contains("true"));
}

#[test]
fn test_scatter_empty() {
    let r = make_task_resource("train");
    assert!(scatter_script(&r).is_none());
}

#[test]
fn test_scatter_with_mappings() {
    let mut r = make_task_resource("train");
    r.scatter = vec![
        "/local/data.csv:/remote/data.csv".to_string(),
        "/local/config.yaml:/remote/config.yaml".to_string(),
    ];
    let script = scatter_script(&r).unwrap();
    assert!(script.contains("cp -r '/local/data.csv' '/remote/data.csv'"));
    assert!(script.contains("cp -r '/local/config.yaml' '/remote/config.yaml'"));
    assert!(script.contains("mkdir -p"));
}

#[test]
fn test_gather_empty() {
    let r = make_task_resource("train");
    assert!(gather_script(&r).is_none());
}

#[test]
fn test_gather_with_mappings() {
    let mut r = make_task_resource("train");
    r.gather = vec!["/remote/model.bin:/local/model.bin".to_string()];
    let script = gather_script(&r).unwrap();
    assert!(script.contains("cp -r '/remote/model.bin' '/local/model.bin'"));
    assert!(script.contains("# FJ-2704: gather artifacts"));
}

#[test]
fn test_apply_with_scatter_and_gather() {
    let mut r = make_task_resource("python train.py");
    r.scatter = vec!["/data/input.csv:/remote/input.csv".to_string()];
    r.gather = vec!["/remote/model.bin:/local/model.bin".to_string()];
    let script = apply_script(&r);
    let scatter_pos = script.find("scatter artifacts").unwrap();
    let cmd_pos = script.find("python train.py").unwrap();
    let gather_pos = script.find("gather artifacts").unwrap();
    assert!(scatter_pos < cmd_pos, "scatter must run before command");
    assert!(cmd_pos < gather_pos, "gather must run after command");
}

#[test]
fn test_apply_scatter_only() {
    let mut r = make_task_resource("train");
    r.scatter = vec!["/a:/b".to_string()];
    let script = apply_script(&r);
    assert!(script.contains("scatter artifacts"));
    assert!(!script.contains("gather artifacts"));
}

#[test]
fn test_apply_gather_only() {
    let mut r = make_task_resource("train");
    r.gather = vec!["/a:/b".to_string()];
    let script = apply_script(&r);
    assert!(!script.contains("scatter artifacts"));
    assert!(script.contains("gather artifacts"));
}

#[test]
fn test_scatter_invalid_mapping_skipped() {
    let mut r = make_task_resource("train");
    r.scatter = vec!["no-colon-here".to_string()];
    let script = scatter_script(&r).unwrap();
    assert!(!script.contains("cp"));
}

#[test]
fn test_pipeline_stages_basic() {
    use crate::core::types::PipelineStage;
    let mut r = make_task_resource("ignored");
    r.stages = vec![
        PipelineStage {
            name: "lint".into(),
            command: Some("cargo clippy".into()),
            gate: false,
            ..Default::default()
        },
        PipelineStage {
            name: "test".into(),
            command: Some("cargo test".into()),
            gate: true,
            ..Default::default()
        },
    ];
    let script = apply_script(&r);
    assert!(script.contains("=== Stage: lint ==="));
    assert!(script.contains("=== Stage: test ==="));
    assert!(script.contains("cargo clippy"));
    assert!(script.contains("cargo test"));
}

#[test]
fn test_pipeline_gate_enforcement() {
    use crate::core::types::PipelineStage;
    let mut r = make_task_resource("ignored");
    r.stages = vec![PipelineStage {
        name: "qa-gate".into(),
        command: Some("check_quality".into()),
        gate: true,
        ..Default::default()
    }];
    let script = apply_script(&r);
    assert!(script.contains("GATE FAILED: qa-gate"));
    assert!(script.contains("exit 1"));
}

#[test]
fn test_pipeline_non_gate_no_abort() {
    use crate::core::types::PipelineStage;
    let mut r = make_task_resource("ignored");
    r.stages = vec![PipelineStage {
        name: "optional".into(),
        command: Some("echo optional".into()),
        gate: false,
        ..Default::default()
    }];
    let script = apply_script(&r);
    assert!(script.contains("echo optional"));
    assert!(!script.contains("GATE FAILED"));
}

#[test]
fn test_pipeline_with_working_dir() {
    use crate::core::types::PipelineStage;
    let mut r = make_task_resource("ignored");
    r.working_dir = Some("/opt/ml".into());
    r.stages = vec![PipelineStage {
        name: "build".into(),
        command: Some("make".into()),
        gate: false,
        ..Default::default()
    }];
    let script = apply_script(&r);
    assert!(script.contains("cd '/opt/ml'"));
}

#[test]
fn test_pipeline_stages_override_command() {
    use crate::core::types::PipelineStage;
    let mut r = make_task_resource("this-is-ignored");
    r.stages = vec![PipelineStage {
        name: "s1".into(),
        command: Some("echo stage1".into()),
        ..Default::default()
    }];
    let script = apply_script(&r);
    assert!(!script.contains("this-is-ignored"));
    assert!(script.contains("echo stage1"));
}

// ── forjar#279: a task could never drift ─────────────────────────────────────

/// The drift observable for a task was `echo 'command=<the YAML text>'` — a
/// PURE FUNCTION OF THE DECLARATION. It cannot ever differ from the config it
/// was generated from, so hashing it answers "is the config the config", and a
/// task could never drift by construction.
///
/// Measured on the paiml fleet when this was found: 151 task resources, ZERO
/// with `output_artifacts` (so every one had this observable), and 186
/// `completion_check`s that the apply path called and the drift path did not.
/// Those resources carry the fleet's network configuration.
#[test]
fn a_task_observable_asks_the_host_not_the_declaration() {
    let mut r = Resource {
        resource_type: ResourceType::Task,
        machine: MachineTarget::Single("m1".to_string()),
        command: Some("systemctl start thing".to_string()),
        ..Default::default()
    };
    r.completion_check = Some("systemctl is-active thing".to_string());

    let q = state_query_script(&r);

    // THE ASSERTION THAT MATTERS: the observable must run the check.
    assert!(
        q.contains("systemctl is-active thing"),
        "the task observable does not consult its completion_check, so it \
         cannot see the host:\n{q}"
    );

    // And must NOT be an echo of the declaration. Without this, appending the
    // check to the old echo would satisfy the assertion above while leaving the
    // digest still dominated by config text.
    assert!(
        !q.contains("command=systemctl start thing"),
        "the observable still echoes the declaration, so it remains a pure \
         function of the config:\n{q}"
    );

    // CHANGING THE COMMAND MUST NOT CHANGE THE OBSERVABLE. That is the whole
    // defect stated as a property: an observable derived from the declaration
    // moves when the declaration moves, which is what made every task look
    // permanently converged.
    let mut r2 = r.clone();
    r2.command = Some("systemctl restart thing --with --different --args".to_string());
    assert_eq!(
        state_query_script(&r2),
        q,
        "editing the command changed the observable — it is still derived from \
         the declaration rather than from the host"
    );
}

/// A task with neither artifacts nor a completion_check has genuinely nothing
/// to observe. It must SAY so rather than echo the declaration, so a caller can
/// tell "unobservable" from "unchanged" — an echo cannot express that
/// difference, which is how the original defect stayed invisible.
#[test]
fn a_task_with_nothing_to_observe_says_so() {
    let r = Resource {
        resource_type: ResourceType::Task,
        machine: MachineTarget::Single("m1".to_string()),
        command: Some("echo hello".to_string()),
        ..Default::default()
    };
    let q = state_query_script(&r);
    assert!(
        q.contains("unobservable:no-completion-check"),
        "an unobservable task must be labelled as such:\n{q}"
    );
}

#[test]
fn state_query_artifacts_resolve_under_working_dir() {
    // #1448: check_script resolves output_artifacts under working_dir, but the
    // drift state query hashed the bare declared name, so drift hashed a file
    // in the wrong directory.
    let mut r = make_task_resource("train");
    r.working_dir = Some("/srv/w".to_string());
    r.output_artifacts = vec!["model.bin".to_string()];
    let script = state_query_script(&r);
    assert!(script.contains("b3sum '/srv/w/model.bin'"), "{script}");
    assert!(script.contains("missing:model.bin"));
}
