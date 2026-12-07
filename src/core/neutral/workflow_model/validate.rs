//! Structural and semantic validation for [`WorkflowModel`].

use super::{ModelStep, ModelStepKind, WorkflowModel, WorkflowModelError as E, MAX_RETRY_ATTEMPTS};
use std::collections::{BTreeMap, BTreeSet};

/// Validate step kinds, targets, DAG acyclicity, reachability, bounds, and class rules.
pub fn validate_workflow_model(model: &WorkflowModel) -> Result<(), E> {
    if model.wf_timeout_s == 0 {
        return Err(E::InvalidTimeout("workflow".into(), 0));
    }
    if model.start.trim().is_empty() || !model.steps.contains_key(&model.start) {
        return Err(E::MissingStartStep(model.start.clone()));
    }
    for (name, step) in &model.steps {
        validate_step(name, step, model)?;
    }
    check_cycles(model)?;
    check_reachability(model)
}

fn validate_step(name: &str, step: &ModelStep, model: &WorkflowModel) -> Result<(), E> {
    let kind = ModelStepKind::parse(&step.kind).ok_or_else(|| E::UnsupportedStepKind {
        step: name.into(),
        kind: step.kind.clone(),
    })?;
    if kind == ModelStepKind::Callback && model.wf_class != "durable" {
        return Err(E::CallbackRequiresDurable(
            name.into(),
            model.wf_class.clone(),
        ));
    }
    if matches!(kind, ModelStepKind::Parallel | ModelStepKind::Choice) && step.branches.is_empty() {
        return Err(E::EmptyBranches(name.into(), step.kind.clone()));
    }
    validate_bounds(name, step)?;
    validate_targets(name, step, &model.steps)
}

fn validate_bounds(name: &str, step: &ModelStep) -> Result<(), E> {
    if let Some(r) = step.retry_max.filter(|&r| r > MAX_RETRY_ATTEMPTS) {
        return Err(E::RetryBoundExceeded(name.into(), r));
    }
    if step.timeout_s == Some(0) {
        return Err(E::InvalidTimeout(name.into(), 0));
    }
    Ok(())
}

fn validate_targets(
    from: &str,
    step: &ModelStep,
    steps: &BTreeMap<String, ModelStep>,
) -> Result<(), E> {
    for target in step.targets() {
        if !steps.contains_key(target) {
            return Err(E::UnknownTarget(from.into(), target.into()));
        }
    }
    Ok(())
}

fn check_cycles(model: &WorkflowModel) -> Result<(), E> {
    let mut color: BTreeMap<&str, u8> = BTreeMap::new();
    for name in model.steps.keys() {
        if color.get(name.as_str()).copied().unwrap_or(0) == 0 {
            dfs_cycle(name, &model.steps, &mut color)?;
        }
    }
    Ok(())
}

fn dfs_cycle<'a>(
    node: &'a str,
    steps: &'a BTreeMap<String, ModelStep>,
    color: &mut BTreeMap<&'a str, u8>,
) -> Result<(), E> {
    color.insert(node, 1);
    if let Some(step) = steps.get(node) {
        for target in step.targets() {
            match color.get(target).copied().unwrap_or(0) {
                1 => return Err(E::CycleDetected(target.into())),
                0 => dfs_cycle(target, steps, color)?,
                _ => {}
            }
        }
    }
    color.insert(node, 2);
    Ok(())
}

fn check_reachability(model: &WorkflowModel) -> Result<(), E> {
    let mut visited: BTreeSet<&str> = BTreeSet::new();
    let mut stack = vec![model.start.as_str()];
    while let Some(node) = stack.pop() {
        if !visited.insert(node) {
            continue;
        }
        if let Some(step) = model.steps.get(node) {
            stack.extend(step.targets());
        }
    }
    for name in model.steps.keys() {
        if !visited.contains(name.as_str()) {
            return Err(E::UnreachableStep(name.clone()));
        }
    }
    Ok(())
}
