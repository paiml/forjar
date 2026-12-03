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
fn pr_job_on_clean_room_fails() {
    let mut f = good();
    f[0].1 = ci_yml(CLEAN);
    assert_fail(&f, "can reach clean-room on a pull_request event");
}

#[test]
fn pr_expression_with_clean_room_fallback_reachable_fails() {
    let mut f = good();
    f[0].1 = ci_yml(
        r#"${{ (github.event_name == 'pull_request' && vars.PR_SPOT_OPTIN == '1' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#,
    );
    assert_fail(&f, "can reach clean-room on a pull_request event");
}

#[test]
fn pr_spot_expression_with_definite_pool_branch_passes() {
    let mut f = good();
    f[0].1 = ci_yml(
        r#"${{ (github.event_name == 'pull_request' && vars.PR_SPOT_OPTIN == '1' && fromJSON('["self-hosted","burst-x64","burst-public"]')) || (github.event_name == 'pull_request' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#,
    );
    assert_pass(&f);
}

#[test]
fn pool_for_pr_that_also_runs_on_push_fails() {
    let mut f = good();
    edit(&mut f, "lint.yml", TIER2_EXPR, "[self-hosted, tier2]");
    assert_fail(&f, "moves on push: a push run must keep clean-room");
}

#[test]
fn gate_seat_on_pr_and_push_is_not_a_move() {
    let mut f = good();
    edit(&mut f, "audit.yml", TIER2_EXPR, "[self-hosted, gate-light]");
    assert_pass(&f);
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
fn local_callee_on_clean_room_is_followed_and_fails() {
    let mut f = good();
    edit(
        &mut f,
        "lint.yml",
        "  clippy:",
        "  call:\n    uses: ./.github/workflows/inner.yml\n  clippy:",
    );
    f.push((
        "inner.yml",
        workflow("  workflow_call:\n", &[("inner", CLEAN)]),
    ));
    assert_fail(&f, "can reach clean-room on a pull_request event");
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
