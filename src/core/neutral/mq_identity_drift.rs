//! FJ-SERVERLESS-001 M08 (§13.1 decision 6): dedicated merge-only GitHub App identity,
//! branch-protection read-back, and drift detection (App missing from bypass list is drift).

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// Allowed least-privilege permission scopes for the dedicated merge GitHub App.
const ALLOWED_MERGE_PERMISSIONS: &[&str] =
    &["contents:write", "pull_requests:write", "checks:read"];

/// Dedicated GitHub App identity with merge-only permissions (§13.1 decision 6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
            key_owner_identity: "merge".to_owned(),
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

/// Desired branch-protection posture for a repository managed by the merge queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchProtectionSpec {
    pub repo: String,
    pub branch: String,
    pub merge_app: MergeAppIdentity,
    pub required_checks: BTreeSet<String>,
    pub allow_force_pushes: bool,
    pub require_linear_history: bool,
}

/// Observed branch-protection posture read back from the GitHub API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedBranchProtection {
    pub repo: String,
    pub branch: String,
    pub app_installed: bool,
    pub observed_permissions: BTreeSet<String>,
    pub bypass_actors: BTreeSet<String>,
    pub required_checks: BTreeSet<String>,
    pub allow_force_pushes: bool,
    pub require_linear_history: bool,
}

/// Typed drift finding produced by [`detect_branch_protection_drift`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BranchProtectionDrift {
    RepoBranchMismatch { expected: String, observed: String },
    MergeAppNotInstalled { repo: String, app_slug: String },
    MissingMergeAppBypass { repo: String, app_slug: String },
    UnauthorizedBypassActor { repo: String, actor: String },
    MissingRequiredCheck { repo: String, check: String },
    ForcePushAllowed { repo: String },
    LinearHistoryDisabled { repo: String },
    OverprivilegedMergeApp { repo: String, excess: Vec<String> },
    WrongKeyOwner { repo: String, owner: String },
}

impl fmt::Display for BranchProtectionDrift {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RepoBranchMismatch { expected, observed } => {
                write!(
                    f,
                    "branch protection target mismatch: expected {expected}, got {observed}"
                )
            }
            Self::MergeAppNotInstalled { repo, app_slug } => {
                write!(f, "{repo}: merge App '{app_slug}' is not installed")
            }
            Self::MissingMergeAppBypass { repo, app_slug } => {
                write!(
                    f,
                    "{repo}: merge App '{app_slug}' missing from bypass list (drift)"
                )
            }
            Self::UnauthorizedBypassActor { repo, actor } => {
                write!(f, "{repo}: unauthorized bypass actor '{actor}'")
            }
            Self::MissingRequiredCheck { repo, check } => {
                write!(
                    f,
                    "{repo}: required check '{check}' removed from branch protection"
                )
            }
            Self::ForcePushAllowed { repo } => {
                write!(f, "{repo}: force pushes enabled on protected branch")
            }
            Self::LinearHistoryDisabled { repo } => {
                write!(
                    f,
                    "{repo}: linear history disabled (required for C-14 fast-forward)"
                )
            }
            Self::OverprivilegedMergeApp { repo, excess } => {
                write!(
                    f,
                    "{repo}: merge App has excess permissions: {}",
                    excess.join(", ")
                )
            }
            Self::WrongKeyOwner { repo, owner } => {
                write!(
                    f,
                    "{repo}: merge App key owned by '{owner}' instead of 'merge'"
                )
            }
        }
    }
}

/// Compare desired [`BranchProtectionSpec`] against API read-back [`ObservedBranchProtection`].
/// Returns an empty `Vec` iff there is zero drift.
pub fn detect_branch_protection_drift(
    spec: &BranchProtectionSpec,
    obs: &ObservedBranchProtection,
) -> Vec<BranchProtectionDrift> {
    let mut drift = Vec::new();
    let expected_target = format!("{}:{}", spec.repo, spec.branch);
    let observed_target = format!("{}:{}", obs.repo, obs.branch);
    if expected_target != observed_target {
        drift.push(BranchProtectionDrift::RepoBranchMismatch {
            expected: expected_target,
            observed: observed_target,
        });
        return drift;
    }
    check_identity_posture(spec, obs, &mut drift);
    check_protection_rules(spec, obs, &mut drift);
    drift
}

fn check_identity_posture(
    spec: &BranchProtectionSpec,
    obs: &ObservedBranchProtection,
    drift: &mut Vec<BranchProtectionDrift>,
) {
    if spec.merge_app.key_owner_identity != "merge" {
        drift.push(BranchProtectionDrift::WrongKeyOwner {
            repo: spec.repo.clone(),
            owner: spec.merge_app.key_owner_identity.clone(),
        });
    }
    if !obs.app_installed {
        drift.push(BranchProtectionDrift::MergeAppNotInstalled {
            repo: spec.repo.clone(),
            app_slug: spec.merge_app.app_slug.clone(),
        });
    }
    let allowed: BTreeSet<&str> = ALLOWED_MERGE_PERMISSIONS.iter().copied().collect();
    let mut excess: Vec<String> = spec.merge_app.excess_permissions();
    for perm in &obs.observed_permissions {
        if !allowed.contains(perm.as_str()) && !excess.contains(perm) {
            excess.push(perm.clone());
        }
    }
    excess.sort();
    if !excess.is_empty() {
        drift.push(BranchProtectionDrift::OverprivilegedMergeApp {
            repo: spec.repo.clone(),
            excess,
        });
    }
}

fn check_protection_rules(
    spec: &BranchProtectionSpec,
    obs: &ObservedBranchProtection,
    drift: &mut Vec<BranchProtectionDrift>,
) {
    let slug_norm = spec.merge_app.app_slug.trim().to_ascii_lowercase();
    let obs_bypass_norm: BTreeSet<String> = obs
        .bypass_actors
        .iter()
        .map(|a| a.trim().to_ascii_lowercase())
        .collect();
    if !obs_bypass_norm.contains(&slug_norm) {
        drift.push(BranchProtectionDrift::MissingMergeAppBypass {
            repo: spec.repo.clone(),
            app_slug: spec.merge_app.app_slug.clone(),
        });
    }
    for actor in &obs.bypass_actors {
        if actor.trim().to_ascii_lowercase() != slug_norm {
            drift.push(BranchProtectionDrift::UnauthorizedBypassActor {
                repo: spec.repo.clone(),
                actor: actor.clone(),
            });
        }
    }
    for req in &spec.required_checks {
        if !obs.required_checks.contains(req) {
            drift.push(BranchProtectionDrift::MissingRequiredCheck {
                repo: spec.repo.clone(),
                check: req.clone(),
            });
        }
    }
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
}

#[cfg(test)]
mod tests {
    use super::{BranchProtectionDrift as D, *};

    fn fixture() -> (BranchProtectionSpec, ObservedBranchProtection) {
        let app = MergeAppIdentity::canonical(9001, "forjar-merge-app");
        let checks: BTreeSet<String> = ["ci/gate", "gate"].into_iter().map(str::to_owned).collect();
        let spec = BranchProtectionSpec {
            repo: "paiml/forjar".into(),
            branch: "main".into(),
            merge_app: app.clone(),
            required_checks: checks.clone(),
            allow_force_pushes: false,
            require_linear_history: true,
        };
        let obs = ObservedBranchProtection {
            repo: "paiml/forjar".into(),
            branch: "main".into(),
            app_installed: true,
            observed_permissions: app.permissions,
            bypass_actors: ["forjar-merge-app".into()].into_iter().collect(),
            required_checks: checks,
            allow_force_pushes: false,
            require_linear_history: true,
        };
        (spec, obs)
    }

    #[test]
    fn clean_posture_has_zero_drift_and_missing_bypass_is_drift() {
        let (spec, mut obs) = fixture();
        assert!(detect_branch_protection_drift(&spec, &obs).is_empty());

        // M08 core falsifier: removing merge App from bypass list is detected as drift
        obs.bypass_actors.clear();
        assert_eq!(
            detect_branch_protection_drift(&spec, &obs),
            vec![D::MissingMergeAppBypass {
                repo: "paiml/forjar".into(),
                app_slug: "forjar-merge-app".into(),
            }]
        );
    }

    #[test]
    fn detects_all_drift_categories_and_formats_display() {
        let (mut spec, mut obs) = fixture();
        spec.merge_app.key_owner_identity = "shared-bot".into();
        obs.app_installed = false;
        obs.observed_permissions
            .insert("administration:write".into());
        obs.bypass_actors.insert("rogue-admin".into());
        obs.required_checks.remove("gate");
        obs.allow_force_pushes = true;
        obs.require_linear_history = false;

        let drift = detect_branch_protection_drift(&spec, &obs);
        assert!(drift.iter().any(|d| matches!(d, D::WrongKeyOwner { .. })));
        assert!(drift
            .iter()
            .any(|d| matches!(d, D::MergeAppNotInstalled { .. })));
        assert!(drift
            .iter()
            .any(|d| matches!(d, D::OverprivilegedMergeApp { .. })));
        assert!(drift
            .iter()
            .any(|d| matches!(d, D::UnauthorizedBypassActor { .. })));
        assert!(drift
            .iter()
            .any(|d| matches!(d, D::MissingRequiredCheck { .. })));
        assert!(drift
            .iter()
            .any(|d| matches!(d, D::ForcePushAllowed { .. })));
        assert!(drift
            .iter()
            .any(|d| matches!(d, D::LinearHistoryDisabled { .. })));
        assert!(drift.iter().all(|d| !d.to_string().is_empty()));

        obs.branch = "dev".into();
        let mismatch = detect_branch_protection_drift(&spec, &obs);
        assert_eq!(mismatch.len(), 1);
        assert!(matches!(mismatch[0], D::RepoBranchMismatch { .. }));
        assert!(!mismatch[0].to_string().is_empty());
    }
}
