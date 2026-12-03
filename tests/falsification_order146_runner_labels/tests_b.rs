use super::tests_a::guarded_clean_room_job;
use super::*;

#[test]
fn plain_never_on_pr_guard_on_clean_room_passes() {
    assert_pass(&guarded_clean_room_job(
        "github.event_name != 'pull_request'",
    ));
}

#[test]
fn wrapped_never_on_pr_guard_on_clean_room_passes() {
    assert_pass(&guarded_clean_room_job(
        "${{ github.event_name != 'pull_request' }}",
    ));
}

#[test]
fn foreign_owner_sovereign_ci_is_an_unlisted_remote() {
    for uses in [
        "someone/repo/.github/workflows/sovereign-ci.yml@x",
        "paiml/.github/.github/workflows/sovereign-ci.yml-fork@x",
    ] {
        let mut f = good();
        edit(
            &mut f,
            "lint.yml",
            "  clippy:",
            &format!("  call:\n    uses: {uses}\n    with:\n      runs_on: '[\"self-hosted\",\"tier2\",\"X64\"]'\n  clippy:"),
        );
        assert_fail(&f, "calls an unlisted remote reusable workflow");
    }
}

#[test]
fn parse_error_fails_closed() {
    let mut f = good();
    f[1].1 = "on: [\njobs: {".into();
    assert_fail(&f, "YAML parse error");
}

#[test]
fn unreadable_directory_entry_is_a_defect() {
    let entries: Vec<std::io::Result<PathBuf>> = vec![Err(std::io::Error::other("boom"))];
    let mut d = Vec::new();
    let paths = collect_paths(entries.into_iter(), Path::new(".github/workflows"), &mut d);
    assert!(paths.is_empty());
    assert_eq!(d.len(), 1, "{d:#?}");
    assert!(d[0].contains("cannot read an entry"));
}

// Lane b842 (agy) findings, pinned one per case.

#[test]
fn empty_release_yml_fails() {
    let mut f = good();
    f[3].1 = String::new();
    assert_fail(&f, "no YAML document");
}

#[test]
fn comment_only_workflow_fails() {
    let mut f = good();
    f[1].1 = "# nothing to run here\n".into();
    assert_fail(&f, "no YAML document");
}

#[test]
fn release_yml_without_jobs_names_every_missing_release_job() {
    let mut f = good();
    f[3].1 = "on:\n  push:\n    tags: ['v*']\n".into();
    assert_fail(&f, "release job missing: release.yml verify");
}

#[test]
fn runs_on_item_with_tag_fails() {
    let mut f = good();
    edit(&mut f, "lint.yml", TIER2_EXPR, "[self-hosted, !!str tier2]");
    assert_fail(&f, "runs-on item carries an anchor, alias or tag (refused)");
}

#[test]
fn runs_on_item_alias_fails() {
    let mut f = good();
    f[2].1 = "on:\n  pull_request:\njobs:\n  base:\n    name: &t tier2\n    runs-on: [self-hosted, gate-light]\n    steps:\n      - run: echo ok\n  audit:\n    runs-on: [self-hosted, *t]\n    steps:\n      - run: echo ok\n".into();
    assert_fail(&f, "runs-on item carries an anchor, alias or tag (refused)");
}

#[test]
fn matrix_runner_item_with_tag_fails() {
    let mut f = good();
    f[3].1 = release_yml("${{ matrix.runner }}\n    strategy:\n      matrix:\n        include:\n          - runner: [self-hosted, !!str clean-room, X64]", CLEAN);
    assert_fail(
        &f,
        "matrix runner carries an anchor, alias or tag (refused)",
    );
}

#[test]
fn matrix_runner_nested_item_fails() {
    let mut f = good();
    f[3].1 = release_yml("${{ matrix.runner }}\n    strategy:\n      matrix:\n        include:\n          - runner: [self-hosted, [clean-room, X64]]", CLEAN);
    assert_fail(&f, "matrix runner has a label that cannot be checked");
}

#[test]
fn sovereign_runs_on_with_expression_fails() {
    let mut f = good();
    f.push(("other.yml", "on:\n  pull_request:\njobs:\n  call:\n    uses: paiml/.github/.github/workflows/sovereign-ci.yml@8adbee1d\n    with:\n      runs_on: '[\"self-hosted\",\"tier2\",\"${{ inputs.pool }}\"]'\n".into()));
    assert_fail(&f, "runs_on contains an expression (cannot be checked)");
}

#[test]
fn uses_with_expression_fails() {
    let mut f = good();
    f.push(("other.yml", "on:\n  pull_request:\njobs:\n  call:\n    uses: 'paiml/.github/.github/workflows/sovereign-ci.yml@${{ inputs.ref }}'\n    with:\n      runs_on: '[\"self-hosted\",\"tier2\",\"X64\"]'\n".into()));
    assert_fail(&f, "uses contains an expression (cannot be checked)");
}

#[test]
fn sovereign_name_in_a_ref_is_not_sovereign_ci() {
    let mut f = good();
    f.push(("other.yml", "on:\n  pull_request:\njobs:\n  call:\n    uses: other-org/repo/.github/workflows/other.yml@sovereign-ci.yml\n    with:\n      runs_on: '[\"self-hosted\",\"tier2\",\"X64\"]'\n".into()));
    assert_fail(&f, "calls an unlisted remote reusable workflow");
}

// usf-cop r2 agy finding (paiml/bashrs#842, lane b842): AGY5 classes, each pinned RED -> GREEN.

// AGY5 class 1: a key that matches a schema key only case-insensitively is refused, never looked up.
#[test]
fn non_canonical_key_case_is_refused() {
    let variants = [
        "On:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    steps:\n      - run: echo ok\n",
        "on:\n  pull_request:\nJOBS:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    steps:\n      - run: echo ok\n",
        "on:\n  pull_request:\njobs:\n  clippy:\n    Runs-On: [self-hosted, tier2]\n    steps:\n      - run: echo ok\n",
        "on:\n  pull_request:\njobs:\n  clippy:\n    Uses: ./.github/workflows/audit.yml\n",
    ];
    for v in variants {
        let mut f = good();
        f[1].1 = v.into();
        assert_fail(&f, "non-canonical key case (refused)");
    }
}

// AGY5 class 1: duplicate detection compares keys case-insensitively.
#[test]
fn duplicate_key_compares_case_insensitively() {
    let mut f = good();
    f[1].1 = "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    Runs-On: [self-hosted, clean-room]\n    steps:\n      - run: echo ok\n".into();
    assert_fail(&f, "duplicate key");
}

// AGY5 class 2: a repeated `<<` is a duplicate key; it is never resolved first-wins.
#[test]
fn repeated_merge_key_is_refused_not_first_wins() {
    let mut f = good();
    f[1].1 = "a: &a\n  runs-on: [self-hosted, tier2]\nb: &b\n  runs-on: [self-hosted, clean-room]\non:\n  pull_request:\njobs:\n  test:\n    <<: *a\n    <<: *b\n    steps:\n      - run: echo ok\n".into();
    assert_fail(&f, "duplicate key <<");
}

// AGY5 class 2 guard: one merge that would reach clean-room on a PR is refused (AGY6: all `<<` are).
#[test]
fn single_merge_key_reaching_clean_room_on_pr_fails() {
    let mut f = good();
    f[1].1 = "a: &a\n  runs-on: [self-hosted, clean-room]\non:\n  pull_request:\njobs:\n  test:\n    <<: *a\n    steps:\n      - run: echo ok\n".into();
    assert_fail(&f, "merge key (refused)");
}

// AGY5 class 3: a scalar runs-on is ONE label. Whitespace and commas do not split it, so a release
// job without an exact clean-room label fails.
#[test]
fn scalar_runs_on_is_one_label_on_a_release_job() {
    for scalar in [
        "self-hosted clean-room X64",
        "self-hosted, clean-room",
        "not clean-room",
    ] {
        let mut f = good();
        f[3].1 = release_yml(scalar, CLEAN);
        assert_fail(
            &f,
            "release job lost clean-room: release.yml build-binaries",
        );
    }
}

// AGY5 class 3: a sovereign-ci runs_on is a JSON list passed as a string; any other scalar is refused.
#[test]
fn sovereign_runs_on_that_is_not_a_json_list_is_refused() {
    let mut f = good();
    f.push(("other.yml", "on:\n  pull_request:\njobs:\n  call:\n    uses: paiml/.github/.github/workflows/sovereign-ci.yml@8adbee1d\n    with:\n      runs_on: 'self-hosted tier2 X64'\n".into()));
    assert_fail(&f, "runs_on is not a JSON list (refused)");
}

// AGY5 class 3: YAML null in every spelling, as a scalar runs-on, names no runner and is refused.
#[test]
fn null_runs_on_is_refused_in_every_spelling() {
    for spelling in ["~", "null", "Null", "NULL", "''", ""] {
        let mut f = good();
        f[1].1 = format!(
            "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: {spelling}\n    steps:\n      - run: echo ok\n"
        );
        assert_fail(&f, "null runs-on (refused)");
    }
}

// AGY5 class 3: a null list item is refused in every spelling, so it cannot satisfy a label check.
#[test]
fn null_list_item_is_refused_in_every_spelling() {
    for item in ["null", "Null", "NULL", "~", "''"] {
        let mut f = good();
        f[1].1 = format!(
            "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, {item}]\n    steps:\n      - run: echo ok\n"
        );
        assert_fail(&f, "null label (refused)");
    }
}

// usf-cop review of 7dacb364 (paiml/forjar#1652, agy b842 AGY6). Schema-key case is enforced by
// POSITION only. User data (job IDs, matrix dimensions, secrets, action inputs, env) may use any
// spelling. A routing key (runs-on, runs_on, uses) is refused in any case variant anywhere.

// AGY6 defect 1 (false positive): user data that spells a schema word in other case PASSES.
#[test]
fn user_data_with_schema_words_in_other_case_passes() {
    let mut f = good();
    f[1].1 = "on:\n  pull_request:\njobs:\n  Push:\n    runs-on: TIER2_PLACEHOLDER\n    strategy:\n      matrix:\n        Runner: [a, b]\n        Type: [x]\n    steps:\n      - uses: actions/checkout@v4\n        with:\n          If: yes\n          Token: abc\n      - run: echo ok\n        env:\n          TOKEN: a\n          token: b\n  Schedule:\n    runs-on: TIER2_PLACEHOLDER\n    secrets:\n      TOKEN: a\n      token: b\n    steps:\n      - run: echo ok\n".replace("TIER2_PLACEHOLDER", TIER2_EXPR);
    assert_pass(&f);
}

// AGY6 defect 1 (refusal): a schema key in a schema position is still refused in any case variant.
#[test]
fn schema_key_case_is_refused_at_schema_positions() {
    let variants = [
        "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    Strategy:\n      matrix:\n        Runner: [a]\n    steps:\n      - run: echo ok\n",
        "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    steps:\n      - Run: echo ok\n        With:\n          x: 1\n",
        "on:\n  Pull_Request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    steps:\n      - run: echo ok\n",
    ];
    for v in variants {
        let mut f = good();
        f[1].1 = v.into();
        assert_fail(&f, "non-canonical key case (refused)");
    }
}

// AGY6 defect 1 (refusal): a routing key in any case variant is refused wherever it sits.
#[test]
fn routing_key_case_variant_is_refused_anywhere() {
    let variants = [
        "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    steps:\n      - uses: actions/checkout@v4\n        with:\n          Runs-On: x\n",
        "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    strategy:\n      matrix:\n        RUNS-ON: [a]\n    steps:\n      - run: echo ok\n",
        "on:\n  pull_request:\njobs:\n  clippy:\n    runs-on: [self-hosted, tier2]\n    secrets:\n      Uses: x\n    steps:\n      - run: echo ok\n",
    ];
    for v in variants {
        let mut f = good();
        f[1].1 = v.into();
        assert_fail(&f, "non-canonical key case (refused)");
    }
}

// AGY6 defect 2: every `<<` merge key is refused, wherever it sits.
#[test]
fn merge_key_anywhere_is_refused() {
    let mut f = good();
    f[1].1 = "a: &a\n  X: 1\non:\n  pull_request:\njobs:\n  test:\n    env:\n      <<: *a\n    runs-on: [self-hosted, tier2]\n    steps:\n      - run: echo ok\n".into();
    assert_fail(&f, "merge key (refused)");
}

// AGY6 defect 3: two workflow files whose names differ only by case are refused, never resolved.
#[test]
fn case_colliding_workflow_filenames_are_refused() {
    let mut f = good();
    f.push(("Build.yml", workflow(PR_TRIGGER, &[("build", TIER2_EXPR)])));
    f.push(("build.yml", workflow(PR_TRIGGER, &[("build", CLEAN)])));
    assert_fail(&f, "case-colliding workflow filenames (refused)");
}

// AGY6 defect 3 guard: a local callee is matched by its exact path; a case variant is missing.
#[test]
fn local_callee_path_is_matched_exactly() {
    let mut f = good();
    f[1].1 =
        "on:\n  pull_request:\njobs:\n  call:\n    uses: ./.github/workflows/Audit.yml\n".into();
    assert_fail(
        &f,
        "local reusable workflow that is missing: ./.github/workflows/Audit.yml",
    );
}

// forjar#1666. GitHub compares strings in an expression case-insensitively, so an upper-case
// `event_name` literal matches a pull_request run: the job runs on a PR and is checked.
#[test]
fn pr_guard_with_upper_case_event_name_still_runs_on_pr() {
    let mut f = good();
    edit(
        &mut f,
        "lint.yml",
        "  clippy:",
        "  remote:\n    if: github.event_name == 'PULL_REQUEST'\n    uses: someone/else/.github/workflows/w.yml@v1\n  clippy:",
    );
    assert_fail(&f, "calls an unlisted remote reusable workflow");
}

// forjar#1666. A lower-case inequality still excludes pull_request, as before the case fold.
#[test]
fn pr_guard_with_lower_case_inequality_still_skips_the_job() {
    let mut f = good();
    edit(
        &mut f,
        "lint.yml",
        "  clippy:",
        "  remote:\n    if: github.event_name != 'pull_request'\n    uses: someone/else/.github/workflows/w.yml@v1\n  clippy:",
    );
    assert_pass(&f);
}

// forjar#1666. The macOS exemption covers a BUILD leg only (BUILD_LEGS). A publish job in
// RELEASE_JOBS keeps clean-room even when its runs-on names the macOS host.
#[test]
fn publish_job_on_macos_host_fails() {
    let mut f = good();
    f[3].1 = release_yml(
        "${{ matrix.runner }}\n    strategy:\n      matrix:\n        include:\n          - runner: [self-hosted, clean-room, X64]",
        "[self-hosted, macOS, mini-builder]",
    );
    assert_fail(
        &f,
        "release job lost clean-room: release.yml publish-release",
    );
}

// forjar#1666. A macOS matrix leg of build-binaries (a BUILD leg) still passes.
#[test]
fn macos_build_leg_in_the_matrix_passes() {
    let mut f = good();
    f[3].1 = release_yml(
        "${{ matrix.runner }}\n    strategy:\n      matrix:\n        include:\n          - runner: [self-hosted, clean-room, X64]\n          - runner: [self-hosted, macOS, mini-builder]",
        CLEAN,
    );
    assert_pass(&f);
}
