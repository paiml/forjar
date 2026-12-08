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

/// Kind of actor appearing on a GitHub branch-protection bypass list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BypassActorKind {
    App,
    Team,
    User,
}

/// Typed branch-protection bypass actor (`kind` + numeric `actor_id` + `slug`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BypassActor {
    pub kind: BypassActorKind,
    pub actor_id: u64,
    pub slug: String,
}

/// Desired branch-protection posture for a repository managed by the merge queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchProtectionSpec {
    pub repo: String,
    pub branch: String,
    pub merge_app: MergeAppIdentity,
    /// Case-sensitive required status check context names.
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
    pub bypass_actors: BTreeSet<BypassActor>,
    pub required_checks: BTreeSet<String>,
    pub allow_force_pushes: bool,
    pub require_linear_history: bool,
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
                write!(f, "target mismatch: expected {expected}, got {observed}")
            }
            Self::InvalidMergeAppIdentity { repo } => {
                write!(
                    f,
                    "{repo}: merge App identity requires non-zero app_id and non-empty slug"
                )
            }
            Self::MergeAppNotInstalled { repo, app_slug } => {
                write!(f, "{repo}: merge App '{app_slug}' is not installed")
            }
            Self::MissingMergeAppPermission { repo, permission } => {
                write!(
                    f,
                    "{repo}: merge App missing required permission '{permission}'"
                )
            }
            Self::MissingMergeAppBypass { repo, app_slug } => {
                write!(
                    f,
                    "{repo}: merge App '{app_slug}' missing from bypass list (drift)"
                )
            }
            Self::UnauthorizedBypassActor { repo, actor } => {
                write!(
                    f,
                    "{repo}: unauthorized {:?} bypass actor '{}' ({})",
                    actor.kind, actor.slug, actor.actor_id
                )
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
                    "{repo}: merge App key owned by '{owner}' instead of '{MERGE_KEY_OWNER}'"
                )
            }
        }
    }
}

/// Compare desired [`BranchProtectionSpec`] against API read-back [`ObservedBranchProtection`].
/// `repo` is compared case-insensitively (GitHub owner/repo semantics); `branch` and
/// `required_checks` are exact. Returns an empty `Vec` iff there is zero drift.
pub fn detect_branch_protection_drift(
    spec: &BranchProtectionSpec,
    obs: &ObservedBranchProtection,
) -> Vec<BranchProtectionDrift> {
    let mut drift = Vec::new();
    if !spec.repo.eq_ignore_ascii_case(&obs.repo) || spec.branch != obs.branch {
        drift.push(BranchProtectionDrift::RepoBranchMismatch {
            expected: format!("{}:{}", spec.repo, spec.branch),
            observed: format!("{}:{}", obs.repo, obs.branch),
        });
        return drift;
    }
    check_identity_posture(spec, obs, &mut drift);
    check_bypass_actors(spec, obs, &mut drift);
    check_protection_rules(spec, obs, &mut drift);
    drift
}

fn check_identity_posture(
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
    if !obs.app_installed {
        drift.push(BranchProtectionDrift::MergeAppNotInstalled {
            repo: spec.repo.clone(),
            app_slug: spec.merge_app.app_slug.clone(),
        });
    }
    // A required scope missing from either the desired spec or the observed App is drift
    // (one finding per scope, reusing MissingMergeAppPermission).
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
    let slug_norm = spec.merge_app.app_slug.trim().to_ascii_lowercase();
    !slug_norm.is_empty()
        && spec.merge_app.app_id != 0
        && actor.kind == BypassActorKind::App
        && actor.actor_id == spec.merge_app.app_id
        && actor.slug.trim().to_ascii_lowercase() == slug_norm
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

fn check_protection_rules(
    spec: &BranchProtectionSpec,
    obs: &ObservedBranchProtection,
    drift: &mut Vec<BranchProtectionDrift>,
) {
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

    fn merge_actor() -> BypassActor {
        BypassActor {
            kind: BypassActorKind::App,
            actor_id: 9001,
            slug: " Forjar-Merge-App ".into(),
        }
    }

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
            repo: "PAIML/forjar".into(),
            branch: "main".into(),
            app_installed: true,
            observed_permissions: app.permissions,
            bypass_actors: [merge_actor()].into_iter().collect(),
            required_checks: checks,
            allow_force_pushes: false,
            require_linear_history: true,
        };
        (spec, obs)
    }

    #[test]
    fn clean_posture_allows_metadata_read_and_detects_missing_or_impersonated_bypass() {
        let (spec, mut obs) = fixture();
        assert_eq!(detect_branch_protection_drift(&spec, &obs), vec![]);

        // M08 core falsifier: removing merge App from bypass list is drift
        obs.bypass_actors.clear();
        assert_eq!(
            detect_branch_protection_drift(&spec, &obs),
            vec![D::MissingMergeAppBypass {
                repo: "paiml/forjar".into(),
                app_slug: "forjar-merge-app".into(),
            }]
        );

        // Team with same slug and id cannot impersonate the merge App
        let spoof = BypassActor {
            kind: BypassActorKind::Team,
            actor_id: 9001,
            slug: "forjar-merge-app".into(),
        };
        obs.bypass_actors.insert(spoof.clone());
        assert_eq!(
            detect_branch_protection_drift(&spec, &obs),
            vec![
                D::UnauthorizedBypassActor {
                    repo: "paiml/forjar".into(),
                    actor: spoof,
                },
                D::MissingMergeAppBypass {
                    repo: "paiml/forjar".into(),
                    app_slug: "forjar-merge-app".into(),
                },
            ]
        );
    }

    #[test]
    fn same_slug_app_with_wrong_id_is_rejected_as_bypass() {
        let (spec, mut obs) = fixture();
        // Different App reusing the merge App's slug: kind and slug match, id does not.
        let impostor = BypassActor {
            kind: BypassActorKind::App,
            actor_id: 9999,
            slug: "forjar-merge-app".into(),
        };
        obs.bypass_actors = [impostor.clone()].into_iter().collect();
        assert_eq!(
            detect_branch_protection_drift(&spec, &obs),
            vec![
                D::UnauthorizedBypassActor {
                    repo: "paiml/forjar".into(),
                    actor: impostor,
                },
                D::MissingMergeAppBypass {
                    repo: "paiml/forjar".into(),
                    app_slug: "forjar-merge-app".into(),
                },
            ]
        );
    }

    #[test]
    fn zero_app_id_is_invalid_identity_and_never_matches_bypass() {
        let (mut spec, obs) = fixture();
        spec.merge_app.app_id = 0;
        // Zero-id App with the matching slug must not be accepted by the app_id != 0 guard.
        let mut obs = obs;
        obs.bypass_actors = [BypassActor {
            kind: BypassActorKind::App,
            actor_id: 0,
            slug: "forjar-merge-app".into(),
        }]
        .into_iter()
        .collect();
        let drift = detect_branch_protection_drift(&spec, &obs);
        assert!(drift.contains(&D::InvalidMergeAppIdentity {
            repo: "paiml/forjar".into(),
        }));
        assert!(drift.contains(&D::MissingMergeAppBypass {
            repo: "paiml/forjar".into(),
            app_slug: "forjar-merge-app".into(),
        }));
    }

    #[test]
    fn spec_missing_required_scope_is_reported_as_missing_permission() {
        let (mut spec, obs) = fixture();
        spec.merge_app.permissions.remove("pull_requests:write");
        assert_eq!(
            detect_branch_protection_drift(&spec, &obs),
            vec![D::MissingMergeAppPermission {
                repo: "paiml/forjar".into(),
                permission: "pull_requests:write".into(),
            }]
        );
    }

    #[test]
    fn detects_empty_slug_missing_perms_deduped_excess_and_all_drift_variants() {
        let (mut spec, mut obs) = fixture();
        spec.merge_app.app_slug = "  ".into();
        spec.merge_app.key_owner_identity = "shared-bot".into();
        spec.merge_app.permissions.insert("secrets:write".into());
        spec.merge_app
            .permissions
            .insert("administration:write".into());
        obs.app_installed = false;
        obs.observed_permissions.remove("contents:write");
        obs.observed_permissions
            .insert("administration:write".into());
        obs.required_checks.remove("gate");
        obs.allow_force_pushes = true;
        obs.require_linear_history = false;

        let drift = detect_branch_protection_drift(&spec, &obs);
        assert_eq!(
            drift,
            vec![
                D::InvalidMergeAppIdentity {
                    repo: "paiml/forjar".into(),
                },
                D::WrongKeyOwner {
                    repo: "paiml/forjar".into(),
                    owner: "shared-bot".into(),
                },
                D::MergeAppNotInstalled {
                    repo: "paiml/forjar".into(),
                    app_slug: "  ".into(),
                },
                D::MissingMergeAppPermission {
                    repo: "paiml/forjar".into(),
                    permission: "contents:write".into(),
                },
                D::OverprivilegedMergeApp {
                    repo: "paiml/forjar".into(),
                    excess: vec!["administration:write".into(), "secrets:write".into()],
                },
                D::UnauthorizedBypassActor {
                    repo: "paiml/forjar".into(),
                    actor: merge_actor(),
                },
                D::MissingMergeAppBypass {
                    repo: "paiml/forjar".into(),
                    app_slug: "  ".into(),
                },
                D::MissingRequiredCheck {
                    repo: "paiml/forjar".into(),
                    check: "gate".into(),
                },
                D::ForcePushAllowed {
                    repo: "paiml/forjar".into(),
                },
                D::LinearHistoryDisabled {
                    repo: "paiml/forjar".into(),
                },
            ]
        );
        assert!(drift.iter().all(|d| d.to_string().contains("paiml/forjar")));

        obs.branch = "dev".into();
        let mismatch = detect_branch_protection_drift(&spec, &obs);
        assert_eq!(
            mismatch,
            vec![D::RepoBranchMismatch {
                expected: "paiml/forjar:main".into(),
                observed: "PAIML/forjar:dev".into(),
            }]
        );
        assert!(mismatch[0].to_string().contains("target mismatch"));
    }
}
