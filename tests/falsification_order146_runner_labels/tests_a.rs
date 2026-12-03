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

// `vars.*` is an unknown boolean: a comparison on it explores both outcomes. The false outcome
// reaches the clean-room fallback on a pull_request run, so this is a FAIL naming clean-room.
#[test]
fn pr_expression_with_clean_room_fallback_reachable_fails() {
    let mut f = good();
    f[0].1 = ci_yml(
        r#"${{ (github.event_name == 'pull_request' && vars.PR_SPOT_OPTIN == '1' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#,
    );
    assert_fail(&f, "can reach clean-room on a pull_request event");
}

// The spot clause with definite pool branches: both outcomes of the unknown boolean give a pool
// label on PR, so the expression passes.
#[test]
fn pr_spot_expression_with_definite_pool_branch_passes() {
    let mut f = good();
    f[0].1 = ci_yml(
        r#"${{ (github.event_name == 'pull_request' && fromJSON('["self-hosted","burst-x64","burst-public"]')) || (github.event_name == 'pull_request' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#,
    );
    assert_pass(&f);
}

// ORDER 146 rule 3 (ruling): the exact lockfile runs-on at d3ad15e7, with the spot clause on
// `vars.PR_SPOT_OPTIN == '1'`, must pass: both outcomes give literal labels.
#[test]
fn d3ad15e7_lockfile_runs_on_passes() {
    let mut f = good();
    f[0].1 = ci_yml(
        r#"${{ (github.event_name == 'pull_request' && vars.PR_SPOT_OPTIN == '1') && fromJSON('["self-hosted","burst-x64","burst-public"]') || (github.event_name == 'pull_request' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#,
    );
    assert_pass(&f);
}

// The same shape at d3ad15e7 for lint.yml's BURST_OPTIN clause passes.
#[test]
fn d3ad15e7_lint_burst_runs_on_passes() {
    let mut f = good();
    edit(
        &mut f,
        "lint.yml",
        TIER2_EXPR,
        r#"${{ (github.event_name == 'pull_request' && vars.BURST_OPTIN == '1') && fromJSON('["self-hosted","burst-x64"]') || (github.event_name == 'pull_request' && fromJSON('["self-hosted","tier2"]')) || fromJSON('["self-hosted","clean-room"]') }}"#,
    );
    assert_pass(&f);
}

// Rule 3: a comparison on an unknown context is an unknown boolean, not a refusal. A literal
// other than "1" still explores both outcomes, so the false outcome's clean-room fallback is found.
#[test]
fn unknown_comparison_with_literal_true_explores_both_outcomes() {
    let mut f = good();
    f[0].1 = ci_yml(
        r#"${{ (github.event_name == 'pull_request' && vars.PR_SPOT_OPTIN == 'true' && fromJSON('["self-hosted","burst-x64","burst-public"]')) || (github.event_name == 'pull_request' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#,
    );
    assert_pass(&f);
    f[0].1 = ci_yml(
        r#"${{ (github.event_name == 'pull_request' && vars.PR_SPOT_OPTIN == 'true' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#,
    );
    assert_fail(&f, "can reach clean-room on a pull_request event");
}

// usf-cop review of d3ad15e7 (paiml/forjar#1652, agy AGY7). One test per finding.

// AGY7 finding 1: a pull_request_target job runs with github.event_name = pull_request_target.
#[test]
fn pull_request_target_guard_on_clean_room_fails() {
    let mut f = good();
    f[1].1 = workflow("  pull_request_target:\n", &[("guard", CLEAN)]).replace(
        "  guard:\n    runs-on",
        "  guard:\n    if: github.event_name != 'pull_request'\n    runs-on",
    );
    assert_fail(&f, "can reach clean-room on a pull_request_target event");
}

#[test]
fn pull_request_target_fallback_expression_fails() {
    let mut f = good();
    f[1].1 = workflow("  pull_request_target:\n", &[("clippy", TIER2_EXPR)]);
    assert_fail(&f, "can reach clean-room on a pull_request_target event");
}

// AGY7 finding 4: GitHub compares strings case-insensitively and coerces '' to false.
#[test]
fn event_name_comparison_is_case_insensitive_and_coerces() {
    assert_fail(
        &guarded_clean_room_job("github.event_name == 'PULL_REQUEST'"),
        "can reach clean-room on a pull_request event",
    );
    assert_fail(
        &guarded_clean_room_job("false == ''"),
        "can reach clean-room on a pull_request event",
    );
}

// AGY7 finding 3: vars.* is an unknown context; a branch that depends on it is refused.
#[test]
fn unknown_context_branch_in_runs_on_is_refused() {
    let mut f = good();
    f[0].1 = ci_yml(
        r#"${{ (github.event_name == 'pull_request' && (vars.RUNNER || fromJSON('["self-hosted","tier2","X64"]'))) || fromJSON('["self-hosted","clean-room","X64"]') }}"#,
    );
    assert_fail(&f, "cannot be evaluated");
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
