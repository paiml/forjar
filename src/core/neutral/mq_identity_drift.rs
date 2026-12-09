//! FJ-SERVERLESS-001 M08 (§13.1 decision 6): dedicated merge-only GitHub App identity,
//! branch-protection posture comparator, and drift detection (App missing from bypass list
//! is drift). GitHub API read-back wiring lives in the live adapter layer; this module holds
//! the pure typed identity and drift comparator.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// Required key owner identity for the dedicated merge GitHub App.
pub const MERGE_KEY_OWNER: &str = "merge";

/// Required least-privilege permission scopes for the merge App to fast-forward PRs.
const REQUIRED_MERGE_PERMISSIONS: &[&str] =
    &["contents:write", "pull_requests:write", "checks:read"];

/// Allowed permission scopes (includes GitHub's automatic `metadata:read` grant).
const ALLOWED_MERGE_PERMISSIONS: &[&str] = &[
    "contents:write",
    "pull_requests:write",
    "checks:read",
    "metadata:read",
];

/// Dedicated GitHub App identity with merge-only permissions (§13.1 decision 6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeAppIdentity {
    pub app_id: u64,
    pub app_slug: String,
    pub permissions: BTreeSet<String>,
    pub key_owner_identity: String,
}

impl MergeAppIdentity {
    /// Construct the canonical least-privilege merge App identity.
    pub fn canonical(app_id: u64, app_slug: impl Into<String>) -> Self {
        Self {
            app_id,
            app_slug: app_slug.into(),
            permissions: ALLOWED_MERGE_PERMISSIONS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            key_owner_identity: MERGE_KEY_OWNER.to_owned(),
        }
    }

    /// Return any permissions outside the merge-only allow-list.
    pub fn excess_permissions(&self) -> Vec<String> {
        let allowed: BTreeSet<&str> = ALLOWED_MERGE_PERMISSIONS.iter().copied().collect();
        self.permissions
            .iter()
            .filter(|p| !allowed.contains(p.as_str()))
            .cloned()
            .collect()
    }
}

/// Kind of actor appearing on a GitHub branch-protection or ruleset bypass list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BypassActorKind {
    App,
    Team,
    User,
    OrganizationAdmin,
    RepositoryRole,
    DeployKey,
}

/// Typed branch-protection bypass actor (`kind` + numeric `actor_id` + `slug`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BypassActor {
    pub kind: BypassActorKind,
    pub actor_id: u64,
    pub slug: String,
}

/// Desired branch-protection posture for a repository managed by the merge queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BranchProtectionSpec {
    pub repo: String,
    pub branch: String,
    pub merge_app: MergeAppIdentity,
    /// Case-sensitive required status check context names.
    pub required_checks: BTreeSet<String>,
    pub allow_force_pushes: bool,
    pub require_linear_history: bool,
    /// Whether branch protection must also be enforced on repository administrators.
    pub enforce_admins: bool,
}

/// Observed branch-protection posture read back from the GitHub API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedBranchProtection {
    pub repo: String,
    pub branch: String,
    pub app_installed: bool,
    pub observed_key_owner_identity: String,
    pub observed_permissions: BTreeSet<String>,
    pub bypass_actors: BTreeSet<BypassActor>,
    pub required_checks: BTreeSet<String>,
    pub allow_force_pushes: bool,
    pub require_linear_history: bool,
    /// Whether branch protection is enforced on repository administrators (`enforce_admins`).
    pub enforce_admins: bool,
}

/// Typed drift finding produced by [`detect_branch_protection_drift`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BranchProtectionDrift {
    RepoBranchMismatch { expected: String, observed: String },
    InvalidMergeAppIdentity { repo: String },
    MergeAppNotInstalled { repo: String, app_slug: String },
    MissingMergeAppPermission { repo: String, permission: String },
    MissingMergeAppBypass { repo: String, app_slug: String },
    UnauthorizedBypassActor { repo: String, actor: BypassActor },
    EmptyRequiredChecks { repo: String },
    InvalidRequiredCheck { repo: String, check: String },
    MissingRequiredCheck { repo: String, check: String },
    ForcePushAllowed { repo: String },
    LinearHistoryDisabled { repo: String },
    AdminsNotEnforced { repo: String },
    OverprivilegedMergeApp { repo: String, excess: Vec<String> },
    WrongKeyOwner { repo: String, owner: String },
}

impl fmt::Display for BranchProtectionDrift {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RepoBranchMismatch { expected, observed } => {
                write!(f, "target mismatch: expected {expected}, got {observed}")
            }
            Self::InvalidMergeAppIdentity { repo } => write!(
                f,
                "{repo}: merge App identity requires non-zero app_id and non-empty slug"
            ),
            Self::MergeAppNotInstalled { repo, app_slug } => {
                write!(f, "{repo}: merge App '{app_slug}' is not installed")
            }
            Self::MissingMergeAppPermission { repo, permission } => write!(
                f,
                "{repo}: merge App missing required permission '{permission}'"
            ),
            Self::MissingMergeAppBypass { repo, app_slug } => write!(
                f,
                "{repo}: merge App '{app_slug}' missing from bypass list (drift)"
            ),
            Self::UnauthorizedBypassActor { repo, actor } => write!(
                f,
                "{repo}: unauthorized {:?} bypass actor '{}' ({})",
                actor.kind, actor.slug, actor.actor_id
            ),
            Self::EmptyRequiredChecks { repo } => {
                write!(f, "{repo}: required_checks must be non-empty (N18)")
            }
            Self::InvalidRequiredCheck { repo, check } => {
                write!(f, "{repo}: invalid required check name '{check}'")
            }
            Self::MissingRequiredCheck { repo, check } => write!(
                f,
                "{repo}: required check '{check}' removed from branch protection"
            ),
            Self::ForcePushAllowed { repo } => {
                write!(f, "{repo}: force pushes enabled on protected branch")
            }
            Self::LinearHistoryDisabled { repo } => write!(
                f,
                "{repo}: linear history disabled (required for C-14 fast-forward)"
            ),
            Self::AdminsNotEnforced { repo } => write!(
                f,
                "{repo}: branch protection does not enforce rules on administrators"
            ),
            Self::OverprivilegedMergeApp { repo, excess } => write!(
                f,
                "{repo}: merge App has excess permissions: {}",
                excess.join(", ")
            ),
            Self::WrongKeyOwner { repo, owner } => write!(
                f,
                "{repo}: merge App key owned by '{owner}' instead of '{MERGE_KEY_OWNER}'"
            ),
        }
    }
}

/// Compare desired [`BranchProtectionSpec`] against API read-back [`ObservedBranchProtection`].
/// `repo` is compared case-insensitively (GitHub owner/repo semantics); `branch` and
/// `required_checks` are exact. Blank `repo`/`branch` on either side fails closed with
/// `RepoBranchMismatch`; empty `spec.required_checks` fails closed with `EmptyRequiredChecks`;
/// blank or whitespace-padded check names on either `spec` or `obs` fail closed with
/// `InvalidRequiredCheck` (deduplicated per check name). Returns an empty `Vec` iff there is
/// zero drift.
pub fn detect_branch_protection_drift(
    spec: &BranchProtectionSpec,
    obs: &ObservedBranchProtection,
) -> Vec<BranchProtectionDrift> {
    let mut drift = Vec::new();
    let blank_target = spec.repo.trim().is_empty()
        || obs.repo.trim().is_empty()
        || spec.branch.trim().is_empty()
        || obs.branch.trim().is_empty();
    if blank_target || !spec.repo.eq_ignore_ascii_case(&obs.repo) || spec.branch != obs.branch {
        drift.push(BranchProtectionDrift::RepoBranchMismatch {
            expected: format!("{}:{}", spec.repo, spec.branch),
            observed: format!("{}:{}", obs.repo, obs.branch),
        });
        return drift;
    }
    check_identity_fields(spec, obs, &mut drift);
    check_app_permissions(spec, obs, &mut drift);
    check_bypass_actors(spec, obs, &mut drift);
    check_protection_rules(spec, obs, &mut drift);
    drift
}

fn check_identity_fields(
    spec: &BranchProtectionSpec,
    obs: &ObservedBranchProtection,
    drift: &mut Vec<BranchProtectionDrift>,
) {
    if spec.merge_app.app_id == 0 || spec.merge_app.app_slug.trim().is_empty() {
        drift.push(BranchProtectionDrift::InvalidMergeAppIdentity {
            repo: spec.repo.clone(),
        });
    }
    if spec.merge_app.key_owner_identity != MERGE_KEY_OWNER {
        drift.push(BranchProtectionDrift::WrongKeyOwner {
            repo: spec.repo.clone(),
            owner: spec.merge_app.key_owner_identity.clone(),
        });
    }
    if obs.observed_key_owner_identity != MERGE_KEY_OWNER
        && obs.observed_key_owner_identity != spec.merge_app.key_owner_identity
    {
        drift.push(BranchProtectionDrift::WrongKeyOwner {
            repo: spec.repo.clone(),
            owner: obs.observed_key_owner_identity.clone(),
        });
    }
    if !obs.app_installed {
        drift.push(BranchProtectionDrift::MergeAppNotInstalled {
            repo: spec.repo.clone(),
            app_slug: spec.merge_app.app_slug.clone(),
        });
    }
}

fn check_app_permissions(
    spec: &BranchProtectionSpec,
    obs: &ObservedBranchProtection,
    drift: &mut Vec<BranchProtectionDrift>,
) {
    for req in REQUIRED_MERGE_PERMISSIONS {
        if !spec.merge_app.permissions.contains(*req) || !obs.observed_permissions.contains(*req) {
            drift.push(BranchProtectionDrift::MissingMergeAppPermission {
                repo: spec.repo.clone(),
                permission: (*req).to_owned(),
            });
        }
    }
    let allowed: BTreeSet<&str> = ALLOWED_MERGE_PERMISSIONS.iter().copied().collect();
    let mut excess: BTreeSet<String> = spec.merge_app.excess_permissions().into_iter().collect();
    for perm in &obs.observed_permissions {
        if !allowed.contains(perm.as_str()) {
            excess.insert(perm.clone());
        }
    }
    if !excess.is_empty() {
        drift.push(BranchProtectionDrift::OverprivilegedMergeApp {
            repo: spec.repo.clone(),
            excess: excess.into_iter().collect(),
        });
    }
}

fn is_expected_merge_app(spec: &BranchProtectionSpec, actor: &BypassActor) -> bool {
    let slug_norm = spec.merge_app.app_slug.to_ascii_lowercase();
    !spec.merge_app.app_slug.trim().is_empty()
        && spec.merge_app.app_id != 0
        && actor.kind == BypassActorKind::App
        && actor.actor_id == spec.merge_app.app_id
        && actor.slug.to_ascii_lowercase() == slug_norm
}

fn check_bypass_actors(
    spec: &BranchProtectionSpec,
    obs: &ObservedBranchProtection,
    drift: &mut Vec<BranchProtectionDrift>,
) {
    let mut found_merge_app = false;
    for actor in &obs.bypass_actors {
        if is_expected_merge_app(spec, actor) {
            found_merge_app = true;
        } else {
            drift.push(BranchProtectionDrift::UnauthorizedBypassActor {
                repo: spec.repo.clone(),
                actor: actor.clone(),
            });
        }
    }
    if !found_merge_app {
        drift.push(BranchProtectionDrift::MissingMergeAppBypass {
            repo: spec.repo.clone(),
            app_slug: spec.merge_app.app_slug.clone(),
        });
    }
}

fn is_invalid_check_name(check: &str) -> bool {
    check.trim().is_empty() || check.trim() != check
}

fn check_required_checks(
    spec: &BranchProtectionSpec,
    obs: &ObservedBranchProtection,
    drift: &mut Vec<BranchProtectionDrift>,
) {
    if spec.required_checks.is_empty() {
        drift.push(BranchProtectionDrift::EmptyRequiredChecks {
            repo: spec.repo.clone(),
        });
    }
    let mut bad_checks = BTreeSet::new();
    for req in &spec.required_checks {
        if is_invalid_check_name(req) {
            bad_checks.insert(req.as_str());
        } else if !obs.required_checks.contains(req) {
            drift.push(BranchProtectionDrift::MissingRequiredCheck {
                repo: spec.repo.clone(),
                check: req.clone(),
            });
        }
    }
    for obs_chk in &obs.required_checks {
        if is_invalid_check_name(obs_chk) {
            bad_checks.insert(obs_chk.as_str());
        }
    }
    for bad in bad_checks {
        drift.push(BranchProtectionDrift::InvalidRequiredCheck {
            repo: spec.repo.clone(),
            check: bad.to_owned(),
        });
    }
}

fn check_protection_rules(
    spec: &BranchProtectionSpec,
    obs: &ObservedBranchProtection,
    drift: &mut Vec<BranchProtectionDrift>,
) {
    check_required_checks(spec, obs, drift);
    if !spec.allow_force_pushes && obs.allow_force_pushes {
        drift.push(BranchProtectionDrift::ForcePushAllowed {
            repo: spec.repo.clone(),
        });
    }
    if spec.require_linear_history && !obs.require_linear_history {
        drift.push(BranchProtectionDrift::LinearHistoryDisabled {
            repo: spec.repo.clone(),
        });
    }
    if spec.enforce_admins && !obs.enforce_admins {
        drift.push(BranchProtectionDrift::AdminsNotEnforced {
            repo: spec.repo.clone(),
        });
    }
}

#[cfg(test)]
#[path = "mq_identity_drift_tests.rs"]
mod tests;
