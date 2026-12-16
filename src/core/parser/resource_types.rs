//! Type-specific required-field validation for each resource type.

use super::ami_bake_validate::validate_ami_bake;
use super::backup_sync_validate::validate_backup_sync;
use super::cloud_instance_validate::validate_cloud_instance;
use super::cron_network_validate::{validate_cron, validate_network};
use super::disk_budget_validate::validate_disk_budget;
use super::ec2_spot_seat_validate::validate_ec2_spot_seat;
use super::lambda_function_validate::validate_lambda_function;
use super::lambda_url_validate::validate_lambda_url;
use super::nas_archive_validate::validate_nas_archive;
use super::overlay_interface_validate::validate_overlay_interface;
use super::s3_bucket_validate::validate_s3_bucket;
use super::service_exec_validate::validate_service_exec;
use super::sqs_queue_validate::validate_sqs_queue;
use super::*;

/// Validate type-specific required fields for a resource.
pub(super) fn validate_resource_type(
    id: &str,
    resource: &Resource,
    errors: &mut Vec<ValidationError>,
) {
    if let Some(e) = crate::resources::cloud_instance::profile_misplaced(resource) {
        errors.push(ValidationError {
            message: format!("resource '{id}': {e}"),
        });
    }
    match resource.resource_type {
        ResourceType::Package => validate_package(id, resource, errors),
        ResourceType::File => validate_file(id, resource, errors),
        ResourceType::Service => validate_service(id, resource, errors),
        ResourceType::Mount => validate_mount(id, resource, errors),
        ResourceType::User => validate_user(id, resource, errors),
        ResourceType::Docker => validate_docker(id, resource, errors),
        ResourceType::Cron => validate_cron(id, resource, errors),
        ResourceType::Network => validate_network(id, resource, errors),
        ResourceType::Pepita => validate_pepita(id, resource, errors),
        ResourceType::Model => validate_model(id, resource, errors),
        ResourceType::Gpu => validate_gpu(id, resource, errors),
        ResourceType::Recipe => validate_recipe(id, resource, errors),
        ResourceType::Task => validate_task(id, resource, errors),
        ResourceType::WasmBundle | ResourceType::Image => validate_file(id, resource, errors),
        ResourceType::Build => validate_build(id, resource, errors),
        ResourceType::GithubRelease => validate_github_release(id, resource, errors),
        ResourceType::OverlayInterface => validate_overlay_interface(id, resource, errors),
        ResourceType::DiskBudget => validate_disk_budget(id, resource, errors),
        ResourceType::TmpReaper => {
            let templated = [&resource.path, &resource.max_age, &resource.pattern]
                .iter()
                .any(|f| f.as_deref().is_some_and(|v| v.contains("{{")));
            if let (false, Err(e)) = (templated, crate::resources::tmp_reaper::spec_of(resource)) {
                errors.push(ValidationError {
                    message: format!("resource '{id}' (tmp_reaper): {e}"),
                });
            }
        }
        ResourceType::BackupSync => validate_backup_sync(id, resource, errors),
        ResourceType::NasArchive => validate_nas_archive(id, resource, errors),
        ResourceType::CloudInstance => validate_cloud_instance(id, resource, errors),
        ResourceType::S3Bucket => validate_s3_bucket(id, resource, errors),
        // Row 1b validates the declared fields; the refusal stays until row 4 lets iam_role parse.
        ResourceType::IamRole => {
            if let Err(e) = super::iam_role_validate::validate_iam_role_resource(id, resource) {
                errors.push(ValidationError {
                    message: e.into_message(),
                });
            }
            errors.push(ValidationError {
                message: format!("resource '{id}' (iam_role): not yet validated (W05a part 2)"),
            });
        }
        // FJ-SERVERLESS-001 W01d: neutral types are validated by the parser's
        // neutral_validate pass (spec structs, deny_unknown_fields); codegen
        // refuses apply/check/state-query until their provider rows land.
        ResourceType::Function
        | ResourceType::Queue
        | ResourceType::Workflow
        | ResourceType::ServiceIdentity
        | ResourceType::LogSink => {}
        ResourceType::SqsQueue => validate_sqs_queue(id, resource, errors),
        ResourceType::LambdaFunction => validate_lambda_function(id, resource, errors),
        ResourceType::LambdaUrl => validate_lambda_url(id, resource, errors),
        ResourceType::Gate => super::gate_validate::validate_gate(id, resource, errors),
        // The guard needs the whole config to see what `depends_on` names, so
        // it runs from `validate_config` (action_validate::validate_action_guards).
        ResourceType::Action => {}
        ResourceType::AmiBake => validate_ami_bake(id, resource, errors),
        ResourceType::Ec2SpotSeat => validate_ec2_spot_seat(id, resource, errors),
    }
}

fn validate_package(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.packages.is_empty() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (package) has no packages"),
        });
    }
    if resource.provider.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (package) has no provider"),
        });
    }
    // FJ-48: Warn when linux-image-* is installed without matching linux-headers-*
    check_kernel_headers(id, resource, errors);
}

/// Warn when a kernel image package is listed without matching headers.
/// Without headers, DKMS modules (e.g. NVIDIA driver) fail to rebuild.
fn check_kernel_headers(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    for pkg in &resource.packages {
        let suffix = if let Some(s) = pkg.strip_prefix("linux-image-") {
            s
        } else {
            continue;
        };
        let expected_headers = format!("linux-headers-{suffix}");
        if !resource.packages.iter().any(|p| p == &expected_headers) {
            errors.push(ValidationError {
                message: format!(
                    "resource '{id}' installs '{pkg}' without '{expected_headers}' — DKMS modules will fail to build"
                ),
            });
        }
    }
}

fn validate_file(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    // PMAT-989: an image built from `packages:` / `command:` needs no file path.
    // A whitespace-only command is no build step (the build drops it), so it
    // does not count.
    let is_image = resource.resource_type == ResourceType::Image;
    let has_command = resource
        .command
        .as_deref()
        .is_some_and(|c| !c.trim().is_empty());
    let builds_by_exec = is_image && (!resource.packages.is_empty() || has_command);
    if resource.path.is_none() && !builds_by_exec {
        let message = if is_image {
            format!("resource '{id}' (image) has no path, packages or command")
        } else {
            format!("resource '{id}' (file) has no path")
        };
        errors.push(ValidationError { message });
    }
    if resource.content.is_some() && resource.source.is_some() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (file) has both content and source (pick one)"),
        });
    }
    if let Some(ref state) = resource.state {
        let valid = ["file", "directory", "symlink", "absent"];
        if !valid.contains(&state.as_str()) {
            errors.push(ValidationError {
                message: format!(
                    "resource '{}' (file) has invalid state '{}' (expected: {})",
                    id,
                    state,
                    valid.join(", ")
                ),
            });
        }
    }
    if resource.state.as_deref() == Some("symlink") && resource.target.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (file) state=symlink requires a target"),
        });
    }
}

fn validate_service(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.name.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (service) has no name"),
        });
    }
    validate_service_exec(id, resource, errors);
    if let Some(ref state) = resource.state {
        let valid = ["running", "stopped", "enabled", "disabled"];
        if !valid.contains(&state.as_str()) {
            errors.push(ValidationError {
                message: format!(
                    "resource '{}' (service) has invalid state '{}' (expected: {})",
                    id,
                    state,
                    valid.join(", ")
                ),
            });
        }
    }
    validate_service_enablement(id, resource, errors);
}

/// #663: `state: enabled|disabled` IS the boot enablement, so an explicit
/// `enabled:` saying the opposite leaves one declaration with two answers.
/// Refused here rather than resolved silently in favour of either field.
fn validate_service_enablement(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    let implied = match resource.state.as_deref() {
        Some("enabled") => true,
        Some("disabled") => false,
        _ => return,
    };
    if let Some(explicit) = resource.enabled {
        if explicit != implied {
            let state = resource.state.as_deref().unwrap_or_default();
            errors.push(ValidationError {
                message: format!(
                    "resource '{id}' (service): enabled: {explicit} contradicts state: {state} \
                     — drop `enabled:`, or use state: running|stopped to set activity with \
                     enabled: {explicit}"
                ),
            });
        }
    }
}

fn validate_mount(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.source.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (mount) has no source"),
        });
    }
    if resource.path.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (mount) has no path"),
        });
    }
    if resource
        .path
        .as_deref()
        .is_some_and(crate::resources::mount::has_unusable_char)
    {
        errors.push(ValidationError {
            message: format!(
                "resource '{id}' (mount) path holds a newline or other control character"
            ),
        });
    }
    if let Some(ref state) = resource.state {
        let valid = ["mounted", "unmounted", "absent"];
        if !valid.contains(&state.as_str()) {
            errors.push(ValidationError {
                message: format!(
                    "resource '{}' (mount) has invalid state '{}' (expected: {})",
                    id,
                    state,
                    valid.join(", ")
                ),
            });
        }
    }
}

fn validate_user(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.name.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (user) has no name"),
        });
    }
}

fn validate_docker(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.name.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (docker) has no name"),
        });
    }
    if resource.image.is_none() && resource.state.as_deref() != Some("absent") {
        errors.push(ValidationError {
            message: format!("resource '{id}' (docker) has no image"),
        });
    }
    validate_docker_state(id, resource, errors);
    validate_docker_pulled(id, resource, errors);
}

fn validate_docker_state(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    let Some(ref state) = resource.state else {
        return;
    };
    let valid = ["running", "stopped", "absent", "pulled"];
    if !valid.contains(&state.as_str()) {
        errors.push(ValidationError {
            message: format!(
                "resource '{}' (docker) has invalid state '{}' (expected: {})",
                id,
                state,
                valid.join(", ")
            ),
        });
    }
}

/// IMG-001: a pulled image is pinned by content, so a tag alone is rejected.
fn validate_docker_pulled(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.state.as_deref() != Some("pulled") {
        return;
    }
    let Some(ref image) = resource.image else {
        return;
    };
    if crate::resources::docker::image_digest(image).is_none() {
        errors.push(ValidationError {
            message: format!(
                "resource '{id}' (docker) state pulled requires image@sha256:<64 hex digest>, got '{image}'"
            ),
        });
    }
}

fn validate_pepita(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.name.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (pepita) has no name"),
        });
    }
    if let Some(ref state) = resource.state {
        let valid = ["present", "absent"];
        if !valid.contains(&state.as_str()) {
            errors.push(ValidationError {
                message: format!(
                    "resource '{id}' (pepita) has invalid state '{state}' (expected: present, absent)"
                ),
            });
        }
    }
    if resource.overlay_merged.is_some()
        && resource.overlay_lower.is_none()
        && resource.overlay_upper.is_none()
    {
        // overlay_merged without explicit dirs uses defaults -- valid but warn-worthy
    }
    if let Some(ref cpuset) = resource.cpuset {
        if cpuset.is_empty() {
            errors.push(ValidationError {
                message: format!("resource '{id}' (pepita) has empty cpuset"),
            });
        }
    }
}

fn validate_model(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.name.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (model) has no name"),
        });
    }
    if let Some(ref state) = resource.state {
        let valid = ["present", "absent"];
        if !valid.contains(&state.as_str()) {
            errors.push(ValidationError {
                message: format!(
                    "resource '{id}' (model) has invalid state '{state}' (expected: present, absent)"
                ),
            });
        }
    }
}

fn validate_gpu(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.driver_version.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (gpu) has no driver_version"),
        });
    }
    if let Some(ref state) = resource.state {
        let valid = ["present", "absent"];
        if !valid.contains(&state.as_str()) {
            errors.push(ValidationError {
                message: format!(
                    "resource '{id}' (gpu) has invalid state '{state}' (expected: present, absent)"
                ),
            });
        }
    }
}

fn validate_recipe(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.recipe.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (recipe) has no recipe name"),
        });
    }
}

fn validate_task(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    // FJ-2700: Pipeline tasks use stages instead of command
    let is_pipeline = resource
        .task_mode
        .as_ref()
        .is_some_and(|m| *m == crate::core::types::TaskMode::Pipeline);
    // FJ-2725: a phony target need not have a command. make's `all:
    // $(BUILD)/app` is a grouping node — prerequisites, no recipe — and a name
    // listed in `.PHONY` with no rule at all is legal too: `make deny` simply
    // prints "Nothing to be done". forjar's own Makefile has exactly that
    // (a stale `.PHONY` entry), which is how this was found. Inventing a no-op
    // command to satisfy this rule would be less honest than allowing it.
    if resource.command.is_none() && !is_pipeline && !resource.phony {
        errors.push(ValidationError {
            message: format!("resource '{id}' (task) has no command"),
        });
    }
    if is_pipeline && resource.stages.is_empty() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (task pipeline) has no stages"),
        });
    }
    if let Some(ref timeout) = resource.timeout {
        if *timeout == 0 {
            errors.push(ValidationError {
                message: format!(
                    "resource '{id}' (task) has timeout of 0 (use no timeout or a positive value)"
                ),
            });
        }
    }
}

fn validate_build(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.build_machine.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (build) has no build_machine — specify which machine performs the build"),
        });
    }
    if resource.command.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (build) has no command — specify the build command"),
        });
    }
    if resource.source.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (build) has no source — specify the artifact path on the build machine"),
        });
    }
    if resource.target.is_none() {
        errors.push(ValidationError {
            message: format!(
                "resource '{id}' (build) has no target — specify where to deploy the artifact"
            ),
        });
    }
}

fn validate_github_release(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    if resource.repo.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (github_release) has no repo — specify owner/repo (e.g., paiml/forjar)"),
        });
    }
    if resource.binary.is_none() {
        errors.push(ValidationError {
            message: format!("resource '{id}' (github_release) has no binary — specify the binary name to install"),
        });
    }
    if let Some(ref state) = resource.state {
        let valid = ["present", "absent"];
        if !valid.contains(&state.as_str()) {
            errors.push(ValidationError {
                message: format!(
                    "resource '{id}' (github_release) has invalid state '{state}' (expected: present, absent)"
                ),
            });
        }
    }
}
