use super::{BranchProtectionDrift as D, *};

fn merge_actor() -> BypassActor {
    BypassActor {
        kind: BypassActorKind::App,
        actor_id: 9001,
        slug: "Forjar-Merge-App".into(),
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
        enforce_admins: true,
    };
    let obs = ObservedBranchProtection {
        repo: "PAIML/forjar".into(),
        branch: "main".into(),
        app_installed: true,
        observed_key_owner_identity: MERGE_KEY_OWNER.into(),
        observed_permissions: app.permissions,
        bypass_actors: [merge_actor()].into_iter().collect(),
        required_checks: checks,
        allow_force_pushes: false,
        require_linear_history: true,
        enforce_admins: true,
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
fn unauthorized_org_admin_repo_role_and_deploy_key_bypass_actors_are_detected() {
    let (spec, mut obs) = fixture();
    let org_admin = BypassActor {
        kind: BypassActorKind::OrganizationAdmin,
        actor_id: 1,
        slug: "org-admins".into(),
    };
    let repo_role = BypassActor {
        kind: BypassActorKind::RepositoryRole,
        actor_id: 5,
        slug: "maintain".into(),
    };
    let deploy_key = BypassActor {
        kind: BypassActorKind::DeployKey,
        actor_id: 42,
        slug: "ci-deploy-key".into(),
    };
    obs.bypass_actors.insert(org_admin.clone());
    obs.bypass_actors.insert(repo_role.clone());
    obs.bypass_actors.insert(deploy_key.clone());

    let drift = detect_branch_protection_drift(&spec, &obs);
    assert_eq!(
        drift,
        vec![
            D::UnauthorizedBypassActor {
                repo: "paiml/forjar".into(),
                actor: org_admin.clone(),
            },
            D::UnauthorizedBypassActor {
                repo: "paiml/forjar".into(),
                actor: repo_role.clone(),
            },
            D::UnauthorizedBypassActor {
                repo: "paiml/forjar".into(),
                actor: deploy_key.clone(),
            },
        ]
    );

    // Serde round-trip (serialize + deserialize) for all three new BypassActorKind variants
    for (actor, expected_kind_json) in [
        (&org_admin, "\"organization_admin\""),
        (&repo_role, "\"repository_role\""),
        (&deploy_key, "\"deploy_key\""),
    ] {
        assert_eq!(
            serde_json::to_string(&actor.kind).unwrap(),
            expected_kind_json
        );
        let roundtrip: BypassActor =
            serde_json::from_str(&serde_json::to_string(actor).unwrap()).unwrap();
        assert_eq!(&roundtrip, actor);
    }
}

#[test]
fn same_slug_app_with_different_id_is_rejected() {
    let (spec, mut obs) = fixture();
    let rogue = BypassActor {
        kind: BypassActorKind::App,
        actor_id: 9999,
        slug: "forjar-merge-app".into(),
    };
    obs.bypass_actors = [rogue.clone()].into_iter().collect();
    assert_eq!(
        detect_branch_protection_drift(&spec, &obs),
        vec![
            D::UnauthorizedBypassActor {
                repo: "paiml/forjar".into(),
                actor: rogue,
            },
            D::MissingMergeAppBypass {
                repo: "paiml/forjar".into(),
                app_slug: "forjar-merge-app".into(),
            },
        ]
    );
}

#[test]
fn same_id_app_with_different_slug_is_rejected() {
    let (spec, mut obs) = fixture();
    for bad_slug in ["rogue-merge-app", " Forjar-Merge-App "] {
        let wrong_slug = BypassActor {
            kind: BypassActorKind::App,
            actor_id: 9001,
            slug: bad_slug.into(),
        };
        obs.bypass_actors = [wrong_slug.clone()].into_iter().collect();
        assert_eq!(
            detect_branch_protection_drift(&spec, &obs),
            vec![
                D::UnauthorizedBypassActor {
                    repo: "paiml/forjar".into(),
                    actor: wrong_slug,
                },
                D::MissingMergeAppBypass {
                    repo: "paiml/forjar".into(),
                    app_slug: "forjar-merge-app".into(),
                },
            ]
        );
    }
}

#[test]
fn observed_only_excess_permission_is_reported_against_canonical_spec() {
    let (spec, mut obs) = fixture();
    obs.observed_permissions
        .insert("administration:write".into());
    assert_eq!(
        detect_branch_protection_drift(&spec, &obs),
        vec![D::OverprivilegedMergeApp {
            repo: "paiml/forjar".into(),
            excess: vec!["administration:write".into()],
        }]
    );
}

#[test]
fn zero_app_id_is_invalid_identity_and_never_matches_bypass() {
    let (mut spec, mut obs) = fixture();
    spec.merge_app.app_id = 0;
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
fn observed_admins_not_enforced_is_drift_when_spec_requires_enforcement() {
    let (spec, mut obs) = fixture();
    obs.enforce_admins = false;
    let drift = detect_branch_protection_drift(&spec, &obs);
    assert_eq!(
        drift,
        vec![D::AdminsNotEnforced {
            repo: "paiml/forjar".into(),
        }]
    );
    assert!(drift[0].to_string().contains("administrators"));
}

#[test]
fn observed_key_owner_drift_is_detected_even_when_spec_is_canonical() {
    let (mut spec, mut obs) = fixture();
    obs.observed_key_owner_identity = "rogue-bot".into();
    assert_eq!(
        detect_branch_protection_drift(&spec, &obs),
        vec![D::WrongKeyOwner {
            repo: "paiml/forjar".into(),
            owner: "rogue-bot".into(),
        }]
    );

    // Same wrong owner on both sides is deduplicated to a single finding.
    spec.merge_app.key_owner_identity = "rogue-bot".into();
    assert_eq!(
        detect_branch_protection_drift(&spec, &obs),
        vec![D::WrongKeyOwner {
            repo: "paiml/forjar".into(),
            owner: "rogue-bot".into(),
        }]
    );

    // Distinct wrong owners on spec and observed side are both reported.
    obs.observed_key_owner_identity = "other-bot".into();
    assert_eq!(
        detect_branch_protection_drift(&spec, &obs),
        vec![
            D::WrongKeyOwner {
                repo: "paiml/forjar".into(),
                owner: "rogue-bot".into(),
            },
            D::WrongKeyOwner {
                repo: "paiml/forjar".into(),
                owner: "other-bot".into(),
            },
        ]
    );
}

#[test]
fn relaxed_spec_skips_force_push_linear_history_and_admin_checks() {
    let (mut spec, mut obs) = fixture();
    spec.allow_force_pushes = true;
    spec.require_linear_history = false;
    spec.enforce_admins = false;
    obs.allow_force_pushes = true;
    obs.require_linear_history = false;
    obs.enforce_admins = false;
    assert_eq!(detect_branch_protection_drift(&spec, &obs), vec![]);
}

#[test]
fn repo_mismatch_with_matching_branch_returns_early() {
    let (spec, mut obs) = fixture();
    obs.repo = "paiml/other-repo".into();
    obs.allow_force_pushes = true;
    obs.enforce_admins = false;
    let drift = detect_branch_protection_drift(&spec, &obs);
    assert_eq!(
        drift,
        vec![D::RepoBranchMismatch {
            expected: "paiml/forjar:main".into(),
            observed: "paiml/other-repo:main".into(),
        }]
    );
    assert!(drift[0].to_string().contains("target mismatch"));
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
    obs.observed_key_owner_identity = "shared-bot".into();
    obs.observed_permissions.remove("contents:write");
    obs.observed_permissions
        .insert("administration:write".into());
    obs.required_checks.remove("gate");
    obs.allow_force_pushes = true;
    obs.require_linear_history = false;
    obs.enforce_admins = false;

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
            D::AdminsNotEnforced {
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

#[test]
fn blank_target_empty_checks_and_blank_or_padded_check_names_fail_closed() {
    // Blank repo or branch on BOTH sides must fail closed with RepoBranchMismatch
    for (repo, branch) in [
        ("", "main"),
        ("  ", "main"),
        ("paiml/forjar", ""),
        ("paiml/forjar", "  "),
    ] {
        let (mut spec, mut obs) = fixture();
        spec.repo = repo.into();
        obs.repo = repo.into();
        spec.branch = branch.into();
        obs.branch = branch.into();
        assert_eq!(
            detect_branch_protection_drift(&spec, &obs),
            vec![D::RepoBranchMismatch {
                expected: format!("{repo}:{branch}"),
                observed: format!("{repo}:{branch}"),
            }]
        );
    }

    // Empty spec.required_checks fails closed with EmptyRequiredChecks (N18)
    let (mut spec, obs) = fixture();
    spec.required_checks.clear();
    let empty_drift = detect_branch_protection_drift(&spec, &obs);
    assert_eq!(
        empty_drift,
        vec![D::EmptyRequiredChecks {
            repo: "paiml/forjar".into(),
        }]
    );
    assert!(empty_drift[0].to_string().contains("non-empty"));

    // Blank and whitespace-padded required check names fail closed on mirrored, spec-only, and obs-only
    for bad in ["", "  ", " ci/test "] {
        // Mirrored on both sides: reported once (deduplicated)
        let (mut spec, mut obs) = fixture();
        spec.required_checks.insert(bad.into());
        obs.required_checks.insert(bad.into());
        let expected = vec![D::InvalidRequiredCheck {
            repo: "paiml/forjar".into(),
            check: bad.into(),
        }];
        let bad_drift = detect_branch_protection_drift(&spec, &obs);
        assert_eq!(bad_drift, expected);
        assert!(bad_drift[0]
            .to_string()
            .contains("invalid required check name"));

        // Observed-only blank/padded check name fails closed with InvalidRequiredCheck
        let (spec_ok, mut obs_bad) = fixture();
        obs_bad.required_checks.insert(bad.into());
        assert_eq!(detect_branch_protection_drift(&spec_ok, &obs_bad), expected);

        // Spec-only blank/padded check name fails closed with InvalidRequiredCheck (not MissingRequiredCheck)
        let (mut spec_bad, obs_ok) = fixture();
        spec_bad.required_checks.insert(bad.into());
        assert_eq!(detect_branch_protection_drift(&spec_bad, &obs_ok), expected);
    }
}

#[test]
fn identity_and_branch_protection_structs_deny_unknown_fields() {
    fn assert_strict<
        T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    >(
        item: &T,
        extra_key: &str,
    ) {
        let val = serde_json::to_value(item).expect("serialize");
        assert_eq!(
            serde_json::from_value::<T>(val.clone()).expect("roundtrip"),
            *item
        );
        let mut bad = val;
        bad[extra_key] = serde_json::json!(true);
        assert!(serde_json::from_value::<T>(bad)
            .unwrap_err()
            .to_string()
            .contains(extra_key));
    }

    let (spec, obs) = fixture();
    assert_strict(&spec.merge_app, "extra_app");
    assert_strict(&merge_actor(), "extra_actor");
    assert_strict(&spec, "extra_spec");
    assert_strict(&obs, "extra_obs");
}
