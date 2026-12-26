use super::machine::*;
use super::machine_wave::execute_wave_io;
use super::machine_wave_record::{record_wave_outcomes, WaveRecord};
use super::*;

/// FJ-313: Split large waves to respect max_parallel constraint.
pub(super) fn split_waves_by_max_parallel(
    waves: Vec<Vec<String>>,
    max_parallel: Option<usize>,
) -> Vec<Vec<String>> {
    match max_parallel {
        Some(max_p) => waves
            .into_iter()
            .flat_map(|wave| {
                if wave.len() <= max_p {
                    vec![wave]
                } else {
                    wave.chunks(max_p).map(|chunk| chunk.to_vec()).collect()
                }
            })
            .collect(),
        None => waves,
    }
}

/// Finalize a machine apply: save lock, write trace, log completion, build result.
#[allow(clippy::too_many_arguments)]
pub(super) fn finalize_machine(
    cfg: &ApplyConfig,
    lock: &mut StateLock,
    trace_session: &mut tracer::TraceSession,
    machine_name: &str,
    run_id: &str,
    machine_start: &Instant,
    counters: &MachineCounters,
) -> Result<ApplyResult, String> {
    lock.generated_at = eventlog::now_iso8601();
    if cfg.config.policy.lock_file {
        state::save_lock(cfg.state_dir, lock)?;
    }

    if cfg.config.policy.tripwire {
        let _root_span = trace_session.finalize();
        let _ = tracer::write_trace(cfg.state_dir, machine_name, trace_session);
    }

    log_tripwire(
        cfg.state_dir,
        machine_name,
        cfg.config.policy.tripwire,
        ProvenanceEvent::ApplyCompleted {
            machine: machine_name.to_string(),
            run_id: run_id.to_string(),
            resources_converged: counters.converged,
            resources_unchanged: counters.unchanged,
            resources_failed: counters.failed,
            total_seconds: machine_start.elapsed().as_secs_f64(),
        },
    );

    // Refs #390-C: only the resources THIS RUN touched.
    //
    // `build_resource_reports(lock)` mapped the whole persisted lock, so
    // `--report`/`--json` reprinted stale statuses and durations for resources
    // the run never executed -- and filling `details["error"]` without this
    // would have turned an obviously-contentless stale row into a convincing
    // wrong one. The two halves have to land together.
    let touched: std::collections::HashSet<&str> = counters
        .converged_resources
        .iter()
        .chain(counters.failed_resources.iter())
        .map(|s| s.as_str())
        .collect();
    let resource_reports = build_resource_reports(lock, &touched);

    let result = ApplyResult {
        machine: machine_name.to_string(),
        resources_converged: counters.converged,
        resources_unchanged: counters.unchanged,
        resources_failed: counters.failed,
        total_duration: machine_start.elapsed(),
        resource_reports,
    };

    // Note: ephemeral containers are NOT destroyed here.
    // They persist until `forjar destroy` is called, which invokes
    // cleanup_container(). This allows re-apply (idempotency checks)
    // to work against the same running container.

    Ok(result)
}

/// Build per-resource reports from lock state.
fn build_resource_reports(
    lock: &StateLock,
    touched: &std::collections::HashSet<&str>,
) -> Vec<ResourceReport> {
    lock.resources
        .iter()
        .filter(|(id, _)| touched.contains(id.as_str()))
        .map(|(id, rl)| ResourceReport {
            resource_id: id.clone(),
            resource_type: format!("{:?}", rl.resource_type).to_lowercase(),
            status: format!("{:?}", rl.status).to_lowercase(),
            duration_seconds: rl.duration_seconds.unwrap_or(0.0),
            exit_code: None,
            hash: if rl.hash.is_empty() {
                None
            } else {
                Some(rl.hash.clone())
            },
            error: rl
                .details
                .get("error")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
        })
        .collect()
}

/// Cleanup ephemeral container after apply if applicable.
/// Currently unused — ephemeral containers are cleaned up by `forjar destroy`
/// rather than after every apply, enabling re-apply/idempotency checks.
#[allow(dead_code)]
fn cleanup_container_if_needed(cfg: &ApplyConfig, machine: &Machine, machine_name: &str) {
    if machine.is_container_transport() && !cfg.dry_run {
        if let Some(ref container) = machine.container {
            if container.ephemeral {
                if let Err(e) = transport::container::cleanup_container(machine) {
                    eprintln!("warning: container cleanup failed for {machine_name}: {e}");
                }
            }
        }
    }
}

/// Prepared resource for parallel wave execution.
pub(crate) struct PreparedResource {
    pub(crate) change_idx: usize,
    /// Refs #412: carried so the thread can name the resource it is running —
    /// `--trace` and the `--retry` line both report it.
    pub(crate) resource_id: String,
    pub(crate) resolved: Resource,
    pub(crate) use_copia: bool,
    /// FJ-CODEBUILD-001 §4.3: write mode chosen by the overwrite guard.
    pub(crate) apply_mode: codegen::ApplyMode,
}

/// FJ-257: Execute a wave of more than one resource, in parallel.
/// Returns true if jidoka should stop processing further waves.
#[allow(clippy::too_many_arguments)]
pub(super) fn execute_wave_parallel(
    cfg: &ApplyConfig,
    wave: &[String],
    machine_changes: &[&PlannedChange],
    machine: &Machine,
    ctx: &mut RecordCtx,
    trace_session: &mut tracer::TraceSession,
    machine_name: &str,
    counters: &mut MachineCounters,
) -> Result<bool, String> {
    // FJ-63: Filter out resources whose dependencies have failed
    let mut active_ids: Vec<&String> = Vec::new();
    for id in wave {
        if let Some(resource) = cfg.config.resources.get(id) {
            if let Some(failed_dep) = counters.failed_dependency(&resource.depends_on) {
                eprintln!(
                    "JIDOKA: skipping {} — depends on failed '{}'",
                    id, failed_dep
                );
                counters.failed += 1;
                counters.failed_resources.insert(id.clone());
                continue;
            }
        }
        active_ids.push(id);
    }

    if active_ids.is_empty() {
        return Ok(false);
    }

    let wave_changes: Vec<&PlannedChange> = active_ids
        .iter()
        .filter_map(|id| {
            machine_changes
                .iter()
                .find(|c| c.resource_id == **id)
                .copied()
        })
        .collect();

    // Phase 1: Pre-check and prepare
    let (prepared, skipped_or_unchanged) = prepare_wave_resources(
        cfg,
        &wave_changes,
        machine,
        ctx,
        &counters.converged_resources,
    )?;

    // Phase 2: Execute transport I/O in parallel
    let exec_results = execute_wave_io(cfg, &prepared, machine);

    // Phase 3: Record outcomes
    let record = WaveRecord {
        wave_changes: &wave_changes,
        machine_changes,
        skipped_or_unchanged: &skipped_or_unchanged,
        prepared: &prepared,
    };
    record_wave_outcomes(
        cfg,
        &record,
        exec_results,
        machine,
        ctx,
        trace_session,
        machine_name,
        counters,
    )
}

/// FJ-2701 / Refs #412: is this task's declared input set unchanged since its
/// last run? Reports the hit under `--trace`, the way the width-1 path always
/// has. Its own function so `prepare_wave_resources` stays inside the
/// cognitive budget.
fn task_inputs_are_cached(
    cfg: &ApplyConfig,
    ctx: &RecordCtx,
    machine: &Machine,
    resource_id: &str,
    resolved: &Resource,
) -> bool {
    // forjar#501: `--force` is the operator saying "run it". A cache that
    // overrides that is not a cache, it is a refusal — measured: a forced
    // apply over a cached task ran nothing.
    if cfg.force || !(resolved.cache && crate::core::task::declares_inputs(resolved)) {
        return false;
    }
    let Some(cached) = check_task_input_cache(resource_id, resolved, machine, ctx) else {
        return false;
    };
    if cfg.trace {
        eprintln!("[TRACE] {resource_id} cached: {cached}");
    }
    true
}

/// Phase 1: Filter and prepare resources for parallel execution.
#[allow(clippy::type_complexity)]
fn prepare_wave_resources(
    cfg: &ApplyConfig,
    wave_changes: &[&PlannedChange],
    machine: &Machine,
    ctx: &mut RecordCtx,
    converged_resources: &HashSet<String>,
) -> Result<(Vec<PreparedResource>, Vec<(usize, ResourceOutcome)>), String> {
    let mut prepared = Vec::with_capacity(wave_changes.len());
    let mut skipped = Vec::with_capacity(wave_changes.len());

    for (idx, change) in wave_changes.iter().enumerate() {
        if let Some(outcome) = classify_resource(cfg, change, machine, converged_resources) {
            skipped.push((idx, outcome));
            continue;
        }

        let Some(resource) = cfg.config.resources.get(&change.resource_id) else {
            skipped.push((idx, ResourceOutcome::Skipped));
            continue;
        };

        if ctx.tripwire {
            let _ = eventlog::append_event(
                ctx.state_dir,
                ctx.machine_name,
                ProvenanceEvent::ResourceStarted {
                    machine: ctx.machine_name.to_string(),
                    resource: change.resource_id.clone(),
                    action: change.action.to_string(),
                },
            );
        }

        let resolved = resolver::resolve_resource_templates_with_secrets(
            resource,
            &cfg.config.params,
            &cfg.config.machines,
            &cfg.config.secrets,
        )?;
        // FJ-2701: Task input caching — skip execution if inputs are unchanged
        // AND the declared outputs are present and unmodified (forjar#501).
        // Refs #412: the width-1 path has done this since FJ-2701; a wide wave
        // re-ran every cached task.
        if task_inputs_are_cached(cfg, ctx, machine, &change.resource_id, &resolved) {
            settle_cached_row(ctx, &change.resource_id, &resolved);
            skipped.push((idx, ResourceOutcome::Unchanged));
            continue;
        }
        let use_copia = resolved.resource_type == ResourceType::File
            && resolved
                .source
                .as_ref()
                .map(|s| copia::is_eligible(s))
                .unwrap_or(false);
        prepared.push(PreparedResource {
            change_idx: idx,
            resource_id: change.resource_id.clone(),
            resolved,
            use_copia,
            apply_mode: codegen::ApplyMode::Unguarded,
        });
    }

    Ok((prepared, skipped))
}

/// Classify whether a resource should be skipped/unchanged before execution.
fn classify_resource(
    cfg: &ApplyConfig,
    change: &PlannedChange,
    machine: &Machine,
    converged_resources: &HashSet<String>,
) -> Option<ResourceOutcome> {
    if excluded_by_resource_filter(cfg.resource_filter, &change.resource_id) {
        return Some(ResourceOutcome::Skipped);
    }
    let resource = cfg.config.resources.get(&change.resource_id)?;

    let triggered = !resource.triggers.is_empty()
        && resource
            .triggers
            .iter()
            .any(|t| converged_resources.contains(t));
    if change.action == PlanAction::NoOp && !cfg.force && !triggered {
        return Some(ResourceOutcome::Unchanged);
    }
    if should_skip_resource(cfg, resource, machine) {
        return Some(ResourceOutcome::Skipped);
    }
    None
}

/// `-r`: does this resource id fall outside the operator's resource filter?
/// Shared with `lockless_check`, so the host check and the lock record follow
/// the executor's own selection (PMAT-721).
pub(super) fn excluded_by_resource_filter(filter: Option<&str>, resource_id: &str) -> bool {
    filter.is_some_and(|f| resource_id != f)
}

/// `-g`: does this resource fall outside the operator's group filter?
pub(super) fn excluded_by_group_filter(filter: Option<&str>, resource: &Resource) -> bool {
    filter.is_some_and(|g| resource.resource_group.as_deref() != Some(g))
}

/// Check filter/arch/tag/group/when conditions that skip a resource.
fn should_skip_resource(cfg: &ApplyConfig, resource: &Resource, machine: &Machine) -> bool {
    if !resource.arch.is_empty() && !resource.arch.contains(&machine.arch) {
        return true;
    }
    if let Some(tag) = cfg.tag_filter {
        if !resource.tags.iter().any(|t| t == tag) {
            return true;
        }
    }
    if excluded_by_group_filter(cfg.group_filter, resource) {
        return true;
    }
    if let Some(ref when_expr) = resource.when {
        return !conditions::evaluate_when(when_expr, &cfg.config.params, machine).unwrap_or(false);
    }
    false
}
