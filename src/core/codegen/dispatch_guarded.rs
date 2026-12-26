//! FJ-CODEBUILD-001 section 4.3: the guarded-type predicate.
//!
//! A guarded type's write is chosen by the guard at run time (create mode or
//! update mode), never by the apply path alone. Until that guard exists, the
//! only write path that must not reach such a type is [`apply_script`], which
//! refuses it with [`GUARDED_APPLY_REFUSAL`].
//!
//! [`apply_script`]: super::apply_script

use super::dispatch::{handlers, in_declared_privilege_context, NOT_DISPATCHABLE};
use crate::core::error::ForjarError;
use crate::core::types::{Resource, ResourceType};
use provable_contracts_macros::contract;

/// Line emitted by guarded create-mode scripts once object creation succeeds (FJ-CODEBUILD-001 §4.4).
pub(crate) const CREATE_MARKER: &str = "forjar-created: yes";

/// Mode selected by the overwrite guard for a guarded type (FJ-CODEBUILD-001 §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyMode {
    /// Target object is absent; generate create-mode script.
    Create,
    /// Target object is present and owned/adopted; generate update-mode script.
    Update,
    /// Resource was not routed through the overwrite guard.
    Unguarded,
}

/// Per-mode generator lookup for guarded types (`None` for `Unguarded` or pending pairs).
pub(crate) fn guarded_apply(
    resource_type: &ResourceType,
    mode: ApplyMode,
) -> Option<fn(&Resource) -> String> {
    match (resource_type, mode) {
        (_, ApplyMode::Unguarded | ApplyMode::Create | ApplyMode::Update) => None,
    }
}

/// Core apply-script dispatch shared by [`apply_script_mode`] and tests (FJ-CODEBUILD-001 §4.3).
pub(crate) fn apply_script_inner(
    resource: &Resource,
    mode: ApplyMode,
    generator: impl Fn(&Resource, ApplyMode) -> Option<String>,
) -> Result<String, ForjarError> {
    contract_pre_apply_script!(resource);
    if let Some(msg) =
        crate::core::types::neutral_types::not_implemented_until(&resource.resource_type)
    {
        return Err(ForjarError::other(msg));
    }
    if crate::core::resolver::has_unresolved_secret(resource) {
        return Err(ForjarError::other(format!(
            "resource carries an unresolved secret template — the secrets provider \
             did not supply it, and applying would write the placeholder as if it \
             were the credential (type: {})",
            resource.resource_type
        )));
    }
    if resource.state.as_deref() == Some("absent")
        && matches!(
            resource.resource_type,
            ResourceType::Task | ResourceType::Build | ResourceType::WasmBundle
        )
    {
        return Ok(format!(
            "echo 'forjar: {} resources have no absent form — nothing to remove'",
            resource.resource_type
        ));
    }
    let err_msg = if is_guarded(&resource.resource_type) {
        if mode == ApplyMode::Unguarded {
            return Err(ForjarError::other(GUARDED_APPLY_REFUSAL));
        }
        GUARDED_APPLY_REFUSAL
    } else {
        NOT_DISPATCHABLE
    };
    let script = generator(resource, mode).ok_or_else(|| ForjarError::other(err_msg))?;
    Ok(in_declared_privilege_context(resource, script))
}

/// Mode-aware apply script generation (FJ-CODEBUILD-001 §4.3).
#[contract("codegen-dispatch-v1", equation = "apply_script_mode")]
pub fn apply_script_mode(resource: &Resource, mode: ApplyMode) -> Result<String, ForjarError> {
    apply_script_inner(resource, mode, |r, m| {
        if is_guarded(&r.resource_type) {
            guarded_apply(&r.resource_type, m).map(|f| f(r))
        } else {
            handlers(&r.resource_type).map(|h| (h.apply)(r))
        }
    })
}

#[cfg(test)]
pub(super) fn pending_guarded_modes() -> &'static [(ResourceType, ApplyMode)] {
    &[
        (ResourceType::IamRole, ApplyMode::Create),
        (ResourceType::IamRole, ApplyMode::Update),
    ]
}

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
