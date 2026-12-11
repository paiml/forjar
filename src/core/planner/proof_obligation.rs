//! FJ-1385: Proof obligation taxonomy — classify resource operations formally.
//!
//! Every resource operation is classified as one of:
//! - **Idempotent**: `apply(apply(s)) == apply(s)` — safe to re-run
//! - **Monotonic**: only adds state, never removes — safe to layer
//! - **Convergent**: `apply` always reaches the same fixed point from any starting state
//! - **Destructive**: removes state that cannot be reconstructed

use crate::core::types::{PlanAction, ResourceType};

/// Formal proof obligation category for a resource operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProofObligation {
    /// `f(f(x)) = f(x)` — safe to re-run without side effects.
    Idempotent,
    /// Only adds state; never removes or modifies existing state.
    Monotonic,
    /// Reaches same fixed point from any reachable starting state.
    Convergent,
    /// Removes state that may not be reconstructable.
    Destructive,
}

/// Classify a resource type + action pair into its proof obligation category.
pub fn classify(rtype: &ResourceType, action: &PlanAction) -> ProofObligation {
    match action {
        PlanAction::NoOp => ProofObligation::Idempotent,
        PlanAction::Create => classify_create(rtype),
        PlanAction::Update => classify_update(rtype),
        PlanAction::Destroy => classify_destroy(rtype),
    }
}

/// Create operations: file/service/package are idempotent; model is monotonic.
fn classify_create(rtype: &ResourceType) -> ProofObligation {
    match rtype {
        ResourceType::File => ProofObligation::Idempotent,
        ResourceType::Package => ProofObligation::Idempotent,
        ResourceType::Service => ProofObligation::Convergent,
        ResourceType::Mount => ProofObligation::Idempotent,
        ResourceType::User => ProofObligation::Idempotent,
        ResourceType::Cron => ProofObligation::Idempotent,
        ResourceType::Network => ProofObligation::Convergent,
        ResourceType::Docker | ResourceType::Pepita => ProofObligation::Convergent,
        ResourceType::Gpu => ProofObligation::Convergent,
        ResourceType::Model => ProofObligation::Monotonic,
        ResourceType::Recipe => ProofObligation::Convergent,
        ResourceType::Task => ProofObligation::Convergent,
        ResourceType::WasmBundle | ResourceType::Image => ProofObligation::Idempotent,
        ResourceType::Build => ProofObligation::Convergent,
        ResourceType::GithubRelease => ProofObligation::Idempotent,
        ResourceType::OverlayInterface => ProofObligation::Idempotent,
        // Convergent, not idempotent: a second pass legitimately reclaims a
        // different set of paths — the invariant is the watermark it converges
        // to, never the specific deletions it performs to get there.
        ResourceType::DiskBudget => ProofObligation::Convergent,
        // A second apply finds nothing older than max_age: idempotent.
        ResourceType::TmpReaper => ProofObligation::Idempotent,
        // Apply refuses or finds the instance already present: idempotent.
        ResourceType::CloudInstance => ProofObligation::Idempotent,
        // Apply re-asserts every declared property and is a no-op when AWS already agrees.
        ResourceType::S3Bucket => ProofObligation::Idempotent,
        // Create-or-converge on the queue; `state: absent` is the only delete path.
        ResourceType::SqsQueue => ProofObligation::Idempotent,
        ResourceType::LambdaFunction => ProofObligation::Idempotent,
        ResourceType::LambdaUrl => ProofObligation::Idempotent,
        ResourceType::Gate => ProofObligation::Idempotent,
        ResourceType::AmiBake => ProofObligation::Idempotent,
        ResourceType::IamRole => ProofObligation::Idempotent,
        ResourceType::Function => ProofObligation::Idempotent,
        ResourceType::Queue => ProofObligation::Idempotent,
        ResourceType::Workflow => ProofObligation::Idempotent,
        ResourceType::ServiceIdentity => ProofObligation::Idempotent,
        ResourceType::LogSink => ProofObligation::Idempotent,
        // Launch adopts by client token, caps refuse, teardown reads back 0: idempotent.
        ResourceType::Ec2SpotSeat => ProofObligation::Idempotent,
        // A work step changes something and reports no verdict: assume the worst.
        ResourceType::Action => ProofObligation::Destructive,
        // Convergent: repeated passes drive coverage toward the declared
        // threshold; the invariant is verified coverage, not a byte-identical
        // transfer set.
        ResourceType::BackupSync => ProofObligation::Convergent,
        ResourceType::NasArchive => ProofObligation::Convergent,
    }
}

/// Update operations: generally convergent (reach desired state from any current).
fn classify_update(rtype: &ResourceType) -> ProofObligation {
    match rtype {
        ResourceType::File => ProofObligation::Idempotent,
        ResourceType::Package => ProofObligation::Convergent,
        ResourceType::Service => ProofObligation::Convergent,
        _ => ProofObligation::Convergent,
    }
}

/// Destroy operations: service/package are convergent; file/user/model are destructive.
fn classify_destroy(rtype: &ResourceType) -> ProofObligation {
    match rtype {
        ResourceType::Service => ProofObligation::Convergent,
        ResourceType::Package => ProofObligation::Convergent,
        ResourceType::Cron => ProofObligation::Idempotent,
        ResourceType::Mount => ProofObligation::Convergent,
        ResourceType::File => ProofObligation::Destructive,
        ResourceType::User => ProofObligation::Destructive,
        ResourceType::Model => ProofObligation::Destructive,
        ResourceType::Docker | ResourceType::Pepita => ProofObligation::Convergent,
        ResourceType::Network => ProofObligation::Convergent,
        ResourceType::Gpu => ProofObligation::Convergent,
        ResourceType::Recipe => ProofObligation::Convergent,
        ResourceType::Task => ProofObligation::Destructive,
        ResourceType::WasmBundle | ResourceType::Image => ProofObligation::Destructive,
        ResourceType::Build => ProofObligation::Convergent,
        ResourceType::GithubRelease => ProofObligation::Convergent,
        ResourceType::S3Bucket => ProofObligation::Destructive,
        // Destroy deletes the queue and every message in it.
        ResourceType::SqsQueue => ProofObligation::Destructive,
        ResourceType::LambdaFunction => ProofObligation::Destructive,
        ResourceType::LambdaUrl => ProofObligation::Destructive,
        ResourceType::Gate => ProofObligation::Idempotent,
        ResourceType::AmiBake => ProofObligation::Destructive,
        // Removing a role breaks whatever assumes it: destroy is destructive.
        ResourceType::IamRole => ProofObligation::Destructive,
        ResourceType::Function => ProofObligation::Destructive,
        ResourceType::Queue => ProofObligation::Destructive,
        ResourceType::Workflow => ProofObligation::Destructive,
        ResourceType::ServiceIdentity => ProofObligation::Destructive,
        ResourceType::LogSink => ProofObligation::Destructive,
        ResourceType::Ec2SpotSeat => ProofObligation::Destructive,
        // Destroying the declaration deletes nothing it did; the work is already done.
        ResourceType::Action => ProofObligation::Idempotent,
        ResourceType::OverlayInterface
        | ResourceType::DiskBudget
        | ResourceType::BackupSync
        | ResourceType::NasArchive
        | ResourceType::TmpReaper
        | ResourceType::CloudInstance => ProofObligation::Convergent,
    }
}

/// Human-readable label for a proof obligation.
pub fn label(po: &ProofObligation) -> &'static str {
    match po {
        ProofObligation::Idempotent => "idempotent",
        ProofObligation::Monotonic => "monotonic",
        ProofObligation::Convergent => "convergent",
        ProofObligation::Destructive => "destructive",
    }
}

/// Returns true if the obligation is safe to re-run without confirmation.
pub fn is_safe(po: &ProofObligation) -> bool {
    matches!(
        po,
        ProofObligation::Idempotent | ProofObligation::Monotonic | ProofObligation::Convergent
    )
}
