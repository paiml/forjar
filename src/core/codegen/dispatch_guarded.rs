//! FJ-CODEBUILD-001 section 4.3: the guarded-type predicate.
//!
//! A guarded type's write is chosen by the guard at run time (create mode or
//! update mode), never by the apply path alone. Until that guard exists, the
//! only write path that must not reach such a type is [`apply_script`], which
//! refuses it with [`GUARDED_APPLY_REFUSAL`].
//!
//! [`apply_script`]: super::apply_script

use crate::core::types::ResourceType;

/// The refusal `apply_script` gives a guarded type. The text carries no
/// classifier marker word, so `ForjarError::other(..).into_untyped()` keeps the
/// class `Other` it was built with.
pub(crate) const GUARDED_APPLY_REFUSAL: &str =
    "guarded type has no apply script of its own: the guard writes it, apply_script never does";

/// True for the resource types whose apply script is written only through the
/// guard. Exhaustive over `ResourceType`, with no wildcard arm: a new type must
/// be classified here before it compiles.
pub(crate) fn is_guarded(resource_type: &ResourceType) -> bool {
    match resource_type {
        ResourceType::IamRole => true,
        ResourceType::Package
        | ResourceType::File
        | ResourceType::Service
        | ResourceType::Mount
        | ResourceType::User
        | ResourceType::Cron
        | ResourceType::Network
        | ResourceType::Docker
        | ResourceType::Pepita
        | ResourceType::Model
        | ResourceType::Gpu
        | ResourceType::Task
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
        | ResourceType::AmiBake
        | ResourceType::Function
        | ResourceType::Queue
        | ResourceType::Workflow
        | ResourceType::ServiceIdentity
        | ResourceType::LogSink
        | ResourceType::Ec2SpotSeat
        | ResourceType::Recipe
        | ResourceType::Gate
        | ResourceType::Action => false,
    }
}
