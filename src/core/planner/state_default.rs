//! Default desired state per resource type.

use crate::core::types::ResourceType;

/// Get the default desired state for a resource type.
pub(super) fn default_state(resource_type: &ResourceType) -> &'static str {
    match resource_type {
        ResourceType::Package => "present",
        ResourceType::File => "file",
        ResourceType::Service => "running",
        ResourceType::Mount => "mounted",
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
        | ResourceType::AmiBake
        | ResourceType::Ec2SpotSeat
        | ResourceType::Function
        | ResourceType::Queue
        | ResourceType::Workflow
        | ResourceType::ServiceIdentity
        | ResourceType::LogSink => "present",
    }
}
