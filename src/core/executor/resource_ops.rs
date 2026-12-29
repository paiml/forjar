//! Single-resource operations: apply, record success/failure, copia sync, tripwire logging.

use super::*;

/// Outcome of applying a single resource.
pub(crate) enum ResourceOutcome {
    /// Resource converged successfully.
    Converged,
    /// Resource was unchanged (NoOp, not forced).
    Unchanged,
    /// Resource was skipped (filtered out or not found).
    Skipped,
    /// The resource failed; `record_failure` already decided whether the
    /// machine stops and the wave already decided whether to retry.
    Failed,
}

/// Shared context for recording resource outcomes.
pub(crate) struct RecordCtx<'a> {
    pub lock: &'a mut StateLock,
    pub state_dir: &'a std::path::Path,
    pub machine_name: &'a str,
    pub tripwire: bool,
    pub failure_policy: &'a FailurePolicy,
    pub timeout_secs: Option<u64>,
}

fn query_live_hash(
    resolved: &Resource,
    machine: &Machine,
    timeout_secs: Option<u64>,
) -> Option<String> {
    let query = codegen::state_query_script(resolved).ok()?;
    match transport::exec_script_timeout(machine, &query, timeout_secs) {
        Ok(qout) if qout.success() => Some(hasher::hash_string_or_sentinel(
            &observation_mask::masked_for(&qout.stdout, resolved),
        )),
        _ => None,
    }
}

/// Record a successful resource application into the lock and event log.
pub(crate) fn record_success(
    ctx: &mut RecordCtx,
    resource_id: &str,
    resource: &Resource,
    resolved: &Resource,
    machine: &Machine,
    duration: f64,
) {
    let desired_hash = planner::hash_desired_state(resolved);
    let live_hash = query_live_hash(resolved, machine, ctx.timeout_secs);

    let mut details = build_resource_details(resolved, machine);
    observation_mask::record_mask(&mut details, &observation_mask::mask_key(resolved));
    if let Some(ref lh) = live_hash {
        details.insert(
            "live_hash".to_string(),
            serde_yaml_ng::Value::String(lh.clone()),
        );
    }
    crate::core::task::probe::record_io_hashes(resolved, machine, &mut details);

    let previous = ctx.lock.resources.insert(
        resource_id.to_string(),
        ResourceLock {
            resource_type: resource.resource_type.clone(),
            status: ResourceStatus::Converged,
            applied_at: Some(eventlog::now_iso8601()),
            duration_seconds: Some(duration),
            hash: desired_hash.clone(),
            observed: live_hash,
            details,
        },
    );
    let previous_hash = crate::tripwire::eventlog::displaced_hash(previous);

    crate::core::executor::log_tripwire(
        ctx.state_dir,
        ctx.machine_name,
        ctx.tripwire,
        ProvenanceEvent::ResourceConverged {
            machine: ctx.machine_name.to_string(),
            resource: resource_id.to_string(),
            duration_seconds: duration,
            hash: desired_hash,
            previous_hash,
        },
    );
}

/// Record a resource failure into the lock and event log. Returns true if jidoka should stop.
pub(crate) fn record_failure(
    ctx: &mut RecordCtx,
    resource_id: &str,
    resource_type: &ResourceType,
    duration: f64,
    error: &str,
) -> bool {
    // Contract: execution-safety-v1.yaml precondition (pv codegen)
    contract_pre_jidoka_stop!(resource_id);
    ctx.lock.resources.insert(
        resource_id.to_string(),
        ResourceLock {
            resource_type: resource_type.clone(),
            status: ResourceStatus::Failed,
            applied_at: Some(eventlog::now_iso8601()),
            duration_seconds: Some(duration),
            hash: String::new(),
            // A resource that FAILED observed nothing. `None` is correct and
            // load-bearing: drift skips not-observed rather than treating an
            // absent digest as agreement.
            observed: None,
            // Refs #390-C: THE FAILURE TEXT, so machine-readable output carries
            // it. `build_resource_reports` reads `details["error"]`, a key this
            // function never wrote -- so `--json`, `--output events` and
            // `--report` emitted `"error": null` for every failed resource and
            // were strictly WORSE than the console, which at least printed
            // stderr. For a CI pipeline that is the surface that matters.
            //
            // Deferred from 1.24.0 for a real reason: this string lands in
            // `state.lock.yaml`, which is re-serialised and blake3-sidecarred
            // every run and commonly committed. It is safe NOW because #390
            // bounded every one of the six `record_failure` call sites -- before
            // that, an unbounded stderr could have gone into a hashed, committed
            // file.
            details: HashMap::from([(
                "error".to_string(),
                serde_yaml_ng::Value::String(error.to_string()),
            )]),
        },
    );

    crate::core::executor::log_tripwire(
        ctx.state_dir,
        ctx.machine_name,
        ctx.tripwire,
        ProvenanceEvent::ResourceFailed {
            machine: ctx.machine_name.to_string(),
            resource: resource_id.to_string(),
            error: error.to_string(),
        },
    );

    if *ctx.failure_policy == FailurePolicy::StopOnFirst {
        eprintln!(
            "JIDOKA: {}/{} failed — dependents will be skipped: {}",
            ctx.machine_name, resource_id, error
        );
        return true;
    }

    false
}
