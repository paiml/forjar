//! Human-readable descriptions of planned actions.

use crate::core::types::*;

/// Generate a human-readable description of a planned action.
/// The plan line of an action, with every directory it would remove by name.
pub(super) fn describe_action(
    resource_id: &str,
    resource: &Resource,
    action: &PlanAction,
) -> String {
    let line = describe_verb(resource_id, resource, action);
    let dirs = &resource.budget.remove_dirs;
    if dirs.is_empty() || !matches!(action, PlanAction::Create | PlanAction::Update) {
        return line;
    }
    format!(
        "{line}; remove if clean, pushed and unused: {}",
        dirs.join(", ")
    )
}

/// The plan line without the directories.
fn describe_verb(resource_id: &str, resource: &Resource, action: &PlanAction) -> String {
    match action {
        PlanAction::Create => match resource.resource_type {
            ResourceType::Package => {
                let pkgs = resource.packages.join(", ");
                format!("{resource_id}: install {pkgs}")
            }
            ResourceType::File => {
                let path = resource.path.as_deref().unwrap_or("?");
                format!("{resource_id}: create {path}")
            }
            ResourceType::Service => {
                let name = resource.name.as_deref().unwrap_or("?");
                let verb = match resource.state.as_deref() {
                    Some("stopped") => "stop",
                    _ => "start",
                };
                format!("{resource_id}: {verb} {name}")
            }
            ResourceType::Mount => {
                let path = resource.path.as_deref().unwrap_or("?");
                format!("{resource_id}: mount {path}")
            }
            ResourceType::User
            | ResourceType::Docker
            | ResourceType::Pepita
            | ResourceType::Network
            | ResourceType::Cron
            | ResourceType::Model
            | ResourceType::Gpu
            | ResourceType::Task
            | ResourceType::Recipe
            | ResourceType::WasmBundle
            | ResourceType::Image
            | ResourceType::Build
            | ResourceType::GithubRelease
            | ResourceType::OverlayInterface
            | ResourceType::DiskBudget
            | ResourceType::BackupSync
            | ResourceType::NasArchive
            | ResourceType::TmpReaper
            | ResourceType::CloudInstance
            | ResourceType::S3Bucket
            | ResourceType::SqsQueue
            | ResourceType::LambdaFunction
            | ResourceType::LambdaUrl
            | ResourceType::Gate
            | ResourceType::AmiBake
            | ResourceType::IamRole
            | ResourceType::Function
            | ResourceType::Queue
            | ResourceType::Workflow
            | ResourceType::ServiceIdentity
            | ResourceType::LogSink
            | ResourceType::Ec2SpotSeat
            | ResourceType::Action => format!("{resource_id}: create"),
        },
        PlanAction::Update => format!("{resource_id}: update (state changed)"),
        PlanAction::Destroy => format!("{resource_id}: destroy"),
        PlanAction::NoOp => format!("{resource_id}: no changes"),
    }
}
