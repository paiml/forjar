use super::*;

#[test]
fn build_pipeline_state_all_pass() {
    let results = vec![
        StageExecResult {
            name: "lint".into(),
            cached: false,
            exit_code: 0,
            duration_ms: 200,
            input_hash: None,
        },
        StageExecResult {
            name: "test".into(),
            cached: false,
            exit_code: 0,
            duration_ms: 1500,
            input_hash: None,
        },
    ];
    let state = build_pipeline_state(&results);
    assert_eq!(state.status, StageStatus::Passed);
    assert_eq!(state.last_completed, Some(1));
    assert_eq!(state.stages.len(), 2);
    assert_eq!(state.stages[0].status, StageStatus::Passed);
    assert_eq!(state.stages[1].status, StageStatus::Passed);
}

#[test]
fn build_pipeline_state_with_failure() {
    let results = vec![
        StageExecResult {
            name: "build".into(),
            cached: false,
            exit_code: 0,
            duration_ms: 5000,
            input_hash: None,
        },
        StageExecResult {
            name: "test".into(),
            cached: false,
            exit_code: 1,
            duration_ms: 3000,
            input_hash: None,
        },
    ];
    let state = build_pipeline_state(&results);
    assert_eq!(state.status, StageStatus::Failed);
    assert_eq!(state.last_completed, Some(0));
    assert_eq!(state.stages[1].status, StageStatus::Failed);
}

#[test]
fn build_pipeline_state_with_cache_skip() {
    let results = vec![
        StageExecResult {
            name: "pull".into(),
            cached: true,
            exit_code: 0,
            duration_ms: 0,
            input_hash: Some("blake3:abc".into()),
        },
        StageExecResult {
            name: "convert".into(),
            cached: false,
            exit_code: 0,
            duration_ms: 2000,
            input_hash: None,
        },
    ];
    let state = build_pipeline_state(&results);
    assert_eq!(state.status, StageStatus::Passed);
    assert_eq!(state.stages[0].status, StageStatus::Skipped);
    assert_eq!(state.stages[1].status, StageStatus::Passed);
}

#[test]
fn build_pipeline_state_empty() {
    let state = build_pipeline_state(&[]);
    assert_eq!(state.status, StageStatus::Passed);
    assert!(state.stages.is_empty());
    assert!(state.last_completed.is_none());
}

#[test]
fn stage_command_with_cmd() {
    let stage = PipelineStage {
        name: "build".into(),
        command: Some("cargo build --release".into()),
        ..Default::default()
    };
    let cmd = stage_command(&stage);
    assert!(cmd.contains("set -euo pipefail"));
    assert!(cmd.contains("cargo build --release"));
}

#[test]
fn stage_command_no_cmd() {
    let stage = PipelineStage {
        name: "noop".into(),
        command: None,
        ..Default::default()
    };
    let cmd = stage_command(&stage);
    assert_eq!(cmd, "true\n");
}

#[test]
fn format_pipeline_summary_passed() {
    let state = PipelineState {
        stages: vec![
            StageState {
                name: "lint".into(),
                status: StageStatus::Passed,
                exit_code: Some(0),
                duration_ms: Some(200),
                input_hash: None,
            },
            StageState {
                name: "test".into(),
                status: StageStatus::Passed,
                exit_code: Some(0),
                duration_ms: Some(1500),
                input_hash: None,
            },
        ],
        status: StageStatus::Passed,
        last_completed: Some(1),
    };
    let summary = format_pipeline_summary(&state);
    assert!(summary.contains("[   PASS] lint"));
    assert!(summary.contains("[   PASS] test"));
    assert!(summary.contains("Pipeline: PASSED"));
}

#[test]
fn format_pipeline_summary_failed() {
    let state = PipelineState {
        stages: vec![
            StageState {
                name: "build".into(),
                status: StageStatus::Passed,
                exit_code: Some(0),
                duration_ms: Some(5000),
                input_hash: None,
            },
            StageState {
                name: "deploy".into(),
                status: StageStatus::Failed,
                exit_code: Some(1),
                duration_ms: Some(100),
                input_hash: None,
            },
        ],
        status: StageStatus::Failed,
        last_completed: Some(0),
    };
    let summary = format_pipeline_summary(&state);
    assert!(summary.contains("[   FAIL] deploy"));
    assert!(summary.contains("Pipeline: FAILED"));
}

#[test]
fn format_pipeline_summary_with_skip() {
    let state = PipelineState {
        stages: vec![StageState {
            name: "cached".into(),
            status: StageStatus::Skipped,
            exit_code: Some(0),
            duration_ms: Some(0),
            input_hash: Some("hash".into()),
        }],
        status: StageStatus::Passed,
        last_completed: Some(0),
    };
    let summary = format_pipeline_summary(&state);
    assert!(summary.contains("[   SKIP] cached"));
}

#[test]
fn plan_pipeline_no_cache() {
    let stages = vec![
        PipelineStage {
            name: "a".into(),
            ..Default::default()
        },
        PipelineStage {
            name: "b".into(),
            ..Default::default()
        },
    ];
    let plan = plan_pipeline(&stages, &PipelineState::default(), false, Path::new("."));
    assert_eq!(plan.len(), 2);
    assert!(!plan[0].skip);
    assert!(!plan[1].skip);
}

#[test]
fn plan_pipeline_gate_flag() {
    let stages = vec![PipelineStage {
        name: "gate".into(),
        gate: true,
        ..Default::default()
    }];
    let plan = plan_pipeline(&stages, &PipelineState::default(), true, Path::new("."));
    assert!(plan[0].is_gate);
}

#[test]
fn should_skip_no_inputs() {
    let stage = PipelineStage {
        name: "a".into(),
        ..Default::default()
    };
    let state = PipelineState::default();
    assert!(!should_skip_stage(&stage, &state, true, Path::new(".")));
}

#[test]
fn should_skip_no_previous() {
    let stage = PipelineStage {
        name: "a".into(),
        inputs: vec!["*.txt".into()],
        ..Default::default()
    };
    let state = PipelineState::default();
    assert!(!should_skip_stage(&stage, &state, true, Path::new(".")));
}
