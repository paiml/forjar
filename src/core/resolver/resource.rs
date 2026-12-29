use super::template::resolve_template_with_secrets;
use crate::core::types::*;
use std::collections::HashMap;

/// Resolve a single optional string field through the template engine.
fn resolve_opt(
    field: &Option<String>,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> Result<Option<String>, String> {
    match field {
        Some(val) => Ok(Some(resolve_template_with_secrets(
            val, params, machines, secrets,
        )?)),
        None => Ok(None),
    }
}

/// Like `resolve_opt` for a gate field: a `{{` left in the result (the resolver
/// does not re-scan substituted text) is refused instead of passed through.
fn resolve_gate(
    name: &str,
    field: &Option<String>,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> Result<Option<String>, String> {
    let out = resolve_opt(field, params, machines, secrets)?;
    match out.as_deref() {
        Some(v) if v.contains("{{") => Err(format!(
            "{name}: resolved value still contains a template marker `{{{{`; refusing"
        )),
        _ => Ok(out),
    }
}

/// Resolve a list of strings through the template engine.
fn resolve_list(
    items: &[String],
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> Result<Vec<String>, String> {
    items
        .iter()
        .map(|s| resolve_template_with_secrets(s, params, machines, secrets))
        .collect()
}

/// Resolve core string fields (path, content, ownership, etc.).
fn resolve_core_fields(
    r: &mut Resource,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> Result<(), String> {
    r.content = resolve_opt(&r.content, params, machines, secrets)?;
    r.source = resolve_opt(&r.source, params, machines, secrets)?;
    r.path = resolve_opt(&r.path, params, machines, secrets)?;
    r.target = resolve_opt(&r.target, params, machines, secrets)?;
    r.owner = resolve_opt(&r.owner, params, machines, secrets)?;
    r.group = resolve_opt(&r.group, params, machines, secrets)?;
    r.mode = resolve_opt(&r.mode, params, machines, secrets)?;
    r.name = resolve_opt(&r.name, params, machines, secrets)?;
    // PMAT-560: `exec_start: {{params.eph_dir}}/run.sh` is the shape every
    // fleet manifest will use; an unresolved literal would never equal what
    // systemd reports and the parity check would be permanently divergent.
    r.exec.exec_start = resolve_opt(&r.exec.exec_start, params, machines, secrets)?;
    r.exec.exec_sha256 = resolve_opt(&r.exec.exec_sha256, params, machines, secrets)?;
    r.options = resolve_opt(&r.options, params, machines, secrets)?;
    r.command = resolve_opt(&r.command, params, machines, secrets)?;
    r.schedule = resolve_opt(&r.schedule, params, machines, secrets)?;
    r.port = resolve_opt(&r.port, params, machines, secrets)?;
    r.protocol = resolve_opt(&r.protocol, params, machines, secrets)?;
    r.action = resolve_opt(&r.action, params, machines, secrets)?;
    r.from_addr = resolve_opt(&r.from_addr, params, machines, secrets)?;
    r.image = resolve_opt(&r.image, params, machines, secrets)?;
    r.shell = resolve_opt(&r.shell, params, machines, secrets)?;
    r.home = resolve_opt(&r.home, params, machines, secrets)?;
    r.restart = resolve_opt(&r.restart, params, machines, secrets)?;
    r.network = resolve_opt(&r.network, params, machines, secrets)?;
    r.version = resolve_opt(&r.version, params, machines, secrets)?;
    Ok(())
}

/// Resolve GPU, task, and extended string fields.
fn resolve_extended_fields(
    r: &mut Resource,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> Result<(), String> {
    // PMAT-039: GPU / ML model fields
    r.driver_version = resolve_opt(&r.driver_version, params, machines, secrets)?;
    r.cuda_version = resolve_opt(&r.cuda_version, params, machines, secrets)?;
    r.rocm_version = resolve_opt(&r.rocm_version, params, machines, secrets)?;
    r.gpu_backend = resolve_opt(&r.gpu_backend, params, machines, secrets)?;
    r.compute_mode = resolve_opt(&r.compute_mode, params, machines, secrets)?;

    // Task fields (ALB-027)
    r.working_dir = resolve_opt(&r.working_dir, params, machines, secrets)?;
    r.completion_check = resolve_opt(&r.completion_check, params, machines, secrets)?;
    r.pre_apply = resolve_opt(&r.pre_apply, params, machines, secrets)?;
    r.post_apply = resolve_opt(&r.post_apply, params, machines, secrets)?;
    r.script = resolve_opt(&r.script, params, machines, secrets)?;

    // github_release fields
    r.install_dir = resolve_opt(&r.install_dir, params, machines, secrets)?;
    r.repo = resolve_opt(&r.repo, params, machines, secrets)?;
    r.tag = resolve_opt(&r.tag, params, machines, secrets)?;
    r.asset_pattern = resolve_opt(&r.asset_pattern, params, machines, secrets)?;
    r.binary = resolve_opt(&r.binary, params, machines, secrets)?;
    r.build_machine = resolve_opt(&r.build_machine, params, machines, secrets)?;
    Ok(())
}

/// W08a: `lambda_function` fields, env keys and values included.
fn resolve_lambda_fields(
    l: &mut crate::core::types::LambdaSpec,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> Result<(), String> {
    for field in [
        &mut l.lambda_function,
        &mut l.lambda_region,
        &mut l.lambda_arch,
        &mut l.lambda_crate,
        &mut l.lambda_bin,
        &mut l.lambda_role,
        &mut l.lambda_alias,
    ] {
        *field = resolve_opt(field, params, machines, secrets)?;
    }
    let resolve = |v: &str| resolve_template_with_secrets(v, params, machines, secrets);
    l.lambda_env = std::mem::take(&mut l.lambda_env)
        .iter()
        .map(|(k, v)| Ok((resolve(k)?, resolve(v)?)))
        .collect::<Result<_, String>>()?;
    Ok(())
}

fn resolve_cloud_and_aws_fields(
    r: &mut Resource,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> Result<(), String> {
    // FJ-861: cloud_instance fields feed the provider call and the gates.
    r.cloud.region = resolve_opt(&r.cloud.region, params, machines, secrets)?;
    r.cloud.instance_type = resolve_opt(&r.cloud.instance_type, params, machines, secrets)?;
    if let Some(ref types) = r.cloud.instance_types {
        r.cloud.instance_types = Some(resolve_list(types, params, machines, secrets)?);
    }
    r.cloud.max_price = resolve_opt(&r.cloud.max_price, params, machines, secrets)?;
    let cap = &r.cloud.budget_cap_usd_day;
    r.cloud.budget_cap_usd_day =
        resolve_gate("budget_cap_usd_day", cap, params, machines, secrets)?;
    let ks = &r.cloud.kill_switch;
    r.cloud.kill_switch = resolve_gate("kill_switch", ks, params, machines, secrets)?;
    let pg = &r.cloud.parity_gate;
    r.cloud.parity_gate = resolve_gate("parity_gate", pg, params, machines, secrets)?;
    // FJ-CODEBUILD-001 row 1: the region reaches the aws command line.
    // `aws_account` is structural and stays literal (see STRUCTURAL_FIELDS).
    r.cloud.aws.aws_region = resolve_opt(&r.cloud.aws.aws_region, params, machines, secrets)?;
    r.pattern = resolve_opt(&r.pattern, params, machines, secrets)?;
    // forjar#1262: ec2_spot_seat values reaching aws/gh command lines.
    r.spot.owner = resolve_opt(&r.spot.owner, params, machines, secrets)?;
    r.spot.runner_org = resolve_opt(&r.spot.runner_org, params, machines, secrets)?;
    r.spot.region = resolve_opt(&r.spot.region, params, machines, secrets)?;
    // PMAT-1242: s3_bucket names reach the aws command line.
    r.s3.bucket = resolve_opt(&r.s3.bucket, params, machines, secrets)?;
    r.s3.region = resolve_opt(&r.s3.region, params, machines, secrets)?;
    // W08a: every lambda_function string reaches the aws or cargo command line.
    resolve_lambda_fields(&mut r.lambda, params, machines, secrets)?;
    if r.resource_type == ResourceType::LambdaFunction {
        validate_lambda_spec(&r.lambda).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn resolve_serverless_and_backup_fields(
    r: &mut Resource,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> Result<(), String> {
    // W08d: every lambda_url string reaches the aws command line.
    r.lambda_url.url_function = resolve_opt(&r.lambda_url.url_function, params, machines, secrets)?;
    r.lambda_url.url_region = resolve_opt(&r.lambda_url.url_region, params, machines, secrets)?;
    r.lambda_url.url_auth = resolve_opt(&r.lambda_url.url_auth, params, machines, secrets)?;
    r.lambda_url.url_verify = resolve_opt(&r.lambda_url.url_verify, params, machines, secrets)?;
    r.lambda_url.url_qualifier =
        resolve_opt(&r.lambda_url.url_qualifier, params, machines, secrets)?;
    if r.resource_type == ResourceType::LambdaUrl {
        validate_lambda_url_spec(&r.lambda_url).map_err(|e| e.to_string())?;
    }
    // W04: sqs_queue names and region reach the aws command line.
    r.sqs.queue = resolve_opt(&r.sqs.queue, params, machines, secrets)?;
    r.sqs.region = resolve_opt(&r.sqs.region, params, machines, secrets)?;
    r.sqs.dlq = resolve_opt(&r.sqs.dlq, params, machines, secrets)?;
    // Disk budget — the cadence, and every reclaim root. Roots are the paths
    // the reaper DELETES under, so an unexpanded `{{params.home}}` there is not
    // a cosmetic bug: the literal would simply never match and the rule would
    // silently reclaim nothing, which is the exact silent-inertness this
    // resource exists to prevent.
    for rule in &mut r.budget.reclaim {
        rule.roots = resolve_list(&rule.roots, params, machines, secrets)?;
    }
    // Backup sync. `backup_token` is the important one: it arrives as
    // `{{secrets.NAME}}` and an unresolved value would be written into
    // rclone.conf as the literal credential. The sources matter for the same
    // reason budget roots do — an unexpanded path matches nothing, and a backup
    // that silently protects nothing is exactly what this resource replaced.
    r.backup.remote = resolve_opt(&r.backup.remote, params, machines, secrets)?;
    r.backup.remote_type = resolve_opt(&r.backup.remote_type, params, machines, secrets)?;
    r.backup.schedule = resolve_opt(&r.backup.schedule, params, machines, secrets)?;
    // FJ-038: `{{params.home}}`-style templates must expand here too, or the
    // literal reaches the generated archive script and names a path that does
    // not exist.
    r.archive.destination = resolve_opt(&r.archive.destination, params, machines, secrets)?;
    r.archive.schedule = resolve_opt(&r.archive.schedule, params, machines, secrets)?;
    r.archive.dirs = resolve_list(&r.archive.dirs, params, machines, secrets)?;
    r.backup.bandwidth_limit = resolve_opt(&r.backup.bandwidth_limit, params, machines, secrets)?;
    r.backup.token = resolve_opt(&r.backup.token, params, machines, secrets)?;
    r.backup.source = resolve_list(&r.backup.source, params, machines, secrets)?;
    // In the order of the names, so that the first fault is the same one each time (PMAT-2521).
    let mut config: Vec<_> = r.backup.remote_config.iter_mut().collect();
    config.sort_by(|a, b| a.0.cmp(b.0));
    for (_, v) in config {
        *v = resolve_template_with_secrets(v, params, machines, secrets)?;
    }
    Ok(())
}

/// Resolve the build, isolation and overlay fields.
///
/// FJ-2721 (PMAT-199): these were all silently unresolved — a hand-maintained
/// assignment list has no way to notice a field it omits. The worst was
/// `task_inputs`, the field v1.11's whole incremental-build release is about:
/// its sibling `output_artifacts` was resolved, it was not, so a config that
/// templated its inputs got `Apply complete: 0 converged, 1 unchanged` over a
/// stale artifact. `resolver::tests_completeness` now discovers the field set
/// by reflection so the next omission fails a test instead of shipping.
fn resolve_build_and_overlay_fields(
    r: &mut Resource,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> Result<(), String> {
    // Build I/O — consumed by the staleness probe and the executor.
    r.task_inputs = resolve_list(&r.task_inputs, params, machines, secrets)?;
    r.ambient_inputs = resolve_list(&r.ambient_inputs, params, machines, secrets)?;
    r.scatter = resolve_list(&r.scatter, params, machines, secrets)?;
    r.gather = resolve_list(&r.gather, params, machines, secrets)?;
    r.cache_dir = resolve_opt(&r.cache_dir, params, machines, secrets)?;
    // Dispatch/selection strings consumed by the generators.
    r.when = resolve_opt(&r.when, params, machines, secrets)?;
    r.state = resolve_opt(&r.state, params, machines, secrets)?;
    r.provider = resolve_opt(&r.provider, params, machines, secrets)?;
    r.fs_type = resolve_opt(&r.fs_type, params, machines, secrets)?;
    r.groups = resolve_list(&r.groups, params, machines, secrets)?;
    r.ssh_authorized_keys = resolve_list(&r.ssh_authorized_keys, params, machines, secrets)?;
    r.arch = resolve_list(&r.arch, params, machines, secrets)?;
    // Model fields.
    r.checksum = resolve_opt(&r.checksum, params, machines, secrets)?;
    r.format = resolve_opt(&r.format, params, machines, secrets)?;
    r.quantization = resolve_opt(&r.quantization, params, machines, secrets)?;
    // Isolation (pepita).
    r.chroot_dir = resolve_opt(&r.chroot_dir, params, machines, secrets)?;
    r.cpuset = resolve_opt(&r.cpuset, params, machines, secrets)?;
    // Fleet overlay — a templated overlay IP would otherwise be configured
    // literally on the interface.
    r.overlay_ip = resolve_opt(&r.overlay_ip, params, machines, secrets)?;
    r.overlay_iface = resolve_opt(&r.overlay_iface, params, machines, secrets)?;
    r.overlay_lower = resolve_opt(&r.overlay_lower, params, machines, secrets)?;
    r.overlay_upper = resolve_opt(&r.overlay_upper, params, machines, secrets)?;
    r.overlay_work = resolve_opt(&r.overlay_work, params, machines, secrets)?;
    r.overlay_merged = resolve_opt(&r.overlay_merged, params, machines, secrets)?;
    r.budget.schedule = resolve_opt(&r.budget.schedule, params, machines, secrets)?;
    // tmp_reaper: the age and glob decide what gets deleted.
    r.max_age = resolve_opt(&r.max_age, params, machines, secrets)?;

    resolve_cloud_and_aws_fields(r, params, machines, secrets)?;
    resolve_serverless_and_backup_fields(r, params, machines, secrets)
}

/// Resolve pipeline stages.
///
/// `stages` is a `Vec<PipelineStage>`, so a per-field assignment list never
/// reaches it, yet `pipeline_script` splices `command` straight into executed
/// shell and hashes `inputs`/`outputs` for stage caching.
fn resolve_stages(
    r: &mut Resource,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> Result<(), String> {
    for stage in &mut r.stages {
        stage.command = resolve_opt(&stage.command, params, machines, secrets)?;
        stage.inputs = resolve_list(&stage.inputs, params, machines, secrets)?;
        stage.outputs = resolve_list(&stage.outputs, params, machines, secrets)?;
    }
    Ok(())
}

/// Resolve all templates in a resource's string fields.
pub fn resolve_resource_templates(
    resource: &Resource,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
) -> Result<Resource, String> {
    resolve_resource_templates_with_secrets(resource, params, machines, &SecretsConfig::default())
}

/// Resolve all templates with explicit secrets configuration.
pub fn resolve_resource_templates_with_secrets(
    resource: &Resource,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> Result<Resource, String> {
    let mut r = resource.clone();

    resolve_core_fields(&mut r, params, machines, secrets)?;
    resolve_extended_fields(&mut r, params, machines, secrets)?;
    resolve_build_and_overlay_fields(&mut r, params, machines, secrets)?;
    resolve_stages(&mut r, params, machines, secrets)?;

    r.ports = resolve_list(&r.ports, params, machines, secrets)?;
    r.environment = resolve_list(&r.environment, params, machines, secrets)?;
    r.volumes = resolve_list(&r.volumes, params, machines, secrets)?;
    r.packages = resolve_list(&r.packages, params, machines, secrets)?;
    r.output_artifacts = resolve_list(&r.output_artifacts, params, machines, secrets)?;

    Ok(r)
}

/// FJ-1500 (PMAT-197): Resolve a resource's templates, falling back to the
/// unresolved resource on error.
///
/// This is the ONE place that decision is made. It previously lived privately
/// in the planner, and the same bug was then reintroduced twice by callers who
/// passed raw `config.resources` straight through:
///
/// * the planner itself (FJ-154 / #19) — secret-bearing resources replanned as
///   a spurious `Update` forever, violating `f(f(x)) = f(x)`;
/// * `forjar drift` — ANY templated resource reported permanent false drift,
///   and because the apply-time drift gate is global, that blocked every
///   targeted apply fleet-wide (paiml/infra PMAT-196 had to work around it
///   with `--no-tripwire`);
/// * `forjar destroy` — generated destroy scripts containing literal
///   `{{params.*}}` paths.
///
/// Resolving with the SAME `SecretsConfig` the executor uses is load-bearing:
/// resolving with the default (env) provider makes the planner-computed
/// desired hash disagree with the executor-stored hash.
pub fn resolve_or_fallback(
    resource_id: &str,
    resource: &Resource,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> Resource {
    resolve_resource_templates_with_secrets(resource, params, machines, secrets).unwrap_or_else(
        |e| {
            eprintln!("warning: template resolution failed for {resource_id}: {e}");
            resource.clone()
        },
    )
}

/// [`resolve_or_fallback`], also reporting whether any template in the resource
/// resolved a secret-bearing value (see `resolve_template_tainted`). On a
/// resolution failure the unresolved resource is returned with the taint of the
/// templates that did resolve.
pub fn resolve_or_fallback_tainted(
    resource_id: &str,
    resource: &Resource,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> (Resource, bool) {
    super::template::take_resolution_taint();
    let resolved = resolve_or_fallback(resource_id, resource, params, machines, secrets);
    let tainted = super::template::take_resolution_taint();
    (resolved, tainted)
}

/// Resolve every resource in a map. Use this anywhere a whole config is handed
/// to a consumer that compares against live machine state.
pub fn resolve_all(
    resources: &indexmap::IndexMap<String, Resource>,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, Machine>,
    secrets: &SecretsConfig,
) -> indexmap::IndexMap<String, Resource> {
    resources
        .iter()
        .map(|(id, r)| {
            (
                id.clone(),
                resolve_or_fallback(id, r, params, machines, secrets),
            )
        })
        .collect()
}

/// Resource IDs whose RESOLVED form still carries a `{{secrets.*}}` placeholder.
///
/// `resolve_or_fallback` above deliberately returns the UNRESOLVED resource when
/// template resolution fails, so plan/drift/destroy all make the same decision.
/// The cost is that a secret which cannot be resolved survives as the literal
/// string `{{secrets.name}}` — and a credential-shaped placeholder shipped to a
/// machine is not a credential. `forjar apply` must refuse rather than write it.
///
/// Serialising the whole resource, rather than checking a hand-written list of
/// secret-bearing fields, means a newly added field is covered the day it lands.
pub fn unresolved_secret_resources(
    resources: &indexmap::IndexMap<String, Resource>,
) -> Vec<String> {
    resources
        .iter()
        .filter(|(_, r)| has_unresolved_secret(r))
        .map(|(id, _)| id.clone())
        .collect()
}

/// True when this single resource still carries a `{{secrets.*}}` placeholder.
///
/// Checked at the codegen chokepoint so ONE unresolvable secret fails ONE
/// resource, the way `backup_sync` has always behaved — rather than aborting an
/// otherwise-fine apply of the whole machine.
pub fn has_unresolved_secret(resource: &Resource) -> bool {
    serde_yaml_ng::to_string(resource).is_ok_and(|s| s.contains("{{secrets."))
}

/// The text `{{secrets.*}}` references are replaced with when a script is
/// generated only to be LINTED. A plain word: no secret rule can match it, and
/// it is never executed or written anywhere (#685).
pub const LINT_SECRET_PLACEHOLDER: &str = "forjar-lint-placeholder";

/// #685: a copy of `resource` with every `{{secrets.*}}` reference replaced by
/// [`LINT_SECRET_PLACEHOLDER`], or `None` when the copy cannot be built.
///
/// Used by `forjar lint` and the quality gate, which work on the UNRESOLVED
/// config and so cannot call `apply_script` on a secret-bearing resource (the
/// I8 chokepoint refuses it). The copy is for linting only; apply never sees it.
pub fn with_secret_placeholders(resource: &Resource) -> Option<Resource> {
    let yaml = serde_yaml_ng::to_string(resource).ok()?;
    let re = regex::Regex::new(r"\{\{\s*secrets\.[^}]*\}\}").ok()?;
    let replaced = re.replace_all(&yaml, LINT_SECRET_PLACEHOLDER);
    serde_yaml_ng::from_str(&replaced).ok()
}
