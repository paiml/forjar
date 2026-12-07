use super::*;

#[test]
fn the_real_workflow_tree_passes() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows");
    let d = check_dir(&dir);
    assert!(d.is_empty(), "ORDER 146 routing defects: {d:#?}");
}

#[test]
fn good_fixture_passes() {
    assert_pass(&good());
}

#[test]
fn unevaluable_runs_on_fails_closed() {
    let mut f = good();
    f[0].1 =
        ci_yml("${{ (github.event_name != 'pull_request') && fromJSON('[\"self-hosted\"]') }}");
    assert_fail(&f, "cannot be evaluated");
}

#[test]
fn release_job_moved_to_pool_fails() {
    let mut f = good();
    f[3].1 = release_yml("${{ matrix.runner }}\n    strategy:\n      matrix:\n        include:\n          - runner: [self-hosted, clean-room, X64]", "[self-hosted, tier2, X64]");
    assert_fail(
        &f,
        "release job lost clean-room: release.yml publish-release",
    );
}

#[test]
fn release_job_with_plain_pool_label_fails() {
    // A plain (non-expression) runs-on that drops clean-room is a release defect on push.
    let mut f = good();
    f[3].1 = release_yml("[self-hosted, tier2, X64]", CLEAN);
    assert_fail(
        &f,
        "release job lost clean-room: release.yml build-binaries",
    );
}

#[test]
fn release_matrix_leg_on_pool_fails() {
    let mut f = good();
    f[3].1 = release_yml("${{ matrix.runner }}\n    strategy:\n      matrix:\n        include:\n          - runner: [self-hosted, tier2]", CLEAN);
    assert_fail(
        &f,
        "release job lost clean-room: release.yml build-binaries",
    );
}

#[test]
fn release_job_missing_fails() {
    let mut f = good();
    edit(
        &mut f,
        "release.yml",
        "  publish-release:",
        "  publish-renamed:",
    );
    assert_fail(&f, "release job missing: release.yml publish-release");
}

#[test]
fn sovereign_call_on_clean_room_outside_the_signing_caller_fails() {
    let mut f = good();
    f.push((
        "other.yml",
        format!(
            "on:\n{PR_TRIGGER}jobs:\n  call:\n    uses: paiml/.github/.github/workflows/sovereign-ci.yml@8adbee1d\n    with:\n      runs_on: '[\"self-hosted\",\"clean-room\",\"X64\"]'\n"
        ),
    ));
    assert_fail(&f, "passes clean-room (only signing callers may)");
}

#[test]
fn sovereign_call_without_clean_room_on_pool_passes() {
    let mut f = good();
    f.push((
        "other.yml",
        format!(
            "on:\n{PR_TRIGGER}jobs:\n  call:\n    uses: paiml/.github/.github/workflows/sovereign-ci.yml@8adbee1d\n    with:\n      runs_on: '[\"self-hosted\",\"tier2\",\"X64\"]'\n"
        ),
    ));
    assert_pass(&f);
}

#[test]
fn duplicate_key_is_refused_naming_both_lines() {
    let mut f = good();
    edit(
        &mut f,
        "ci.yml",
        "  lockfile:\n    runs-on: ",
        "  lockfile:\n    runs-on: [self-hosted, tier2]\n    runs-on: ",
    );
    assert_fail(&f, "duplicate key runs-on");
}

#[test]
fn anchor_on_runs_on_is_refused() {
    let mut f = good();
    edit(
        &mut f,
        "audit.yml",
        TIER2_EXPR,
        "&pool [self-hosted, tier2]",
    );
    assert_fail(&f, "anchor, alias or tag (refused)");
}

#[test]
fn alias_on_runs_on_is_refused() {
    let mut f = good();
    f[2].1 = "on:\n  pull_request:\njobs:\n  base:\n    runs-on: &clean [self-hosted, clean-room]\n    steps:\n      - run: echo ok\n  audit:\n    runs-on: *clean\n    steps:\n      - run: echo ok\n".into();
    assert_fail(&f, "anchor, alias or tag (refused)");
}

#[test]
fn unlisted_remote_reusable_on_pr_fails() {
    let mut f = good();
    edit(
        &mut f,
        "lint.yml",
        "  clippy:",
        "  remote:\n    uses: someone/else/.github/workflows/w.yml@v1\n  clippy:",
    );
    assert_fail(&f, "calls an unlisted remote reusable workflow");
}

#[test]
fn job_that_never_runs_on_pr_is_not_checked_for_pr_routing() {
    let mut f = good();
    edit(&mut f, "lint.yml", "  clippy:", "  guard:\n    if: github.event_name != 'pull_request'\n    runs-on: [self-hosted, clean-room, X64]\n    steps:\n      - run: echo ok\n  clippy:");
    assert_pass(&f);
}

/// lint.yml (pull_request trigger) with one extra clean-room job whose `if:` is `cond`.
pub(crate) fn guarded_clean_room_job(cond: &str) -> Files {
    let mut f = good();
    edit(
        &mut f,
        "lint.yml",
        "  clippy:",
        &format!("  guard:\n    if: {cond}\n    runs-on: {CLEAN}\n    steps:\n      - run: echo ok\n  clippy:"),
    );
    f
}

#[test]
fn r326b_clean_room_arm64_job_fails() {
    let mut f = good();
    f.push((
        "quorum.yml",
        workflow(DISPATCH, &[("receipt", "[self-hosted, clean-room, ARM64]")]),
    ));
    assert_fail(&f, "combines clean-room with ARM64");
}

#[test]
fn r326b_linux_arm64_without_gx10_fails() {
    let mut f = good();
    f.push((
        "quorum.yml",
        workflow(DISPATCH, &[("receipt", "[self-hosted, Linux, ARM64]")]),
    ));
    assert_fail(&f, "without gx10 opt-in");
}

#[test]
fn r326b_gx10_opt_in_arm64_and_quorum_store_pass() {
    let mut f = good();
    f.push((
        "quorum.yml",
        workflow(
            DISPATCH,
            &[("receipt", "[self-hosted, Linux, ARM64, gx10, quorum-store]")],
        ),
    ));
    edit(
        &mut f,
        "ci.yml",
        "  lockfile:",
        "  arm64-smoke:\n    if: github.event_name != 'pull_request'\n    runs-on: [self-hosted, Linux, ARM64, gx10]\n    steps:\n      - run: echo ok\n  lockfile:",
    );
    assert_pass(&f);
}
