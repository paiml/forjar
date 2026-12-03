use super::*;

// usf-cop AGY1 review of cc2cd1d6 (paiml/forjar#1666). Fail-closed class: whatever the checker
// cannot decide is a defect, never a pass. One test per finding; each was RED before the fix.

const REMOTE: &str = "someone/else/.github/workflows/w.yml@v1";
const CASE_PUSH: &str = r#"${{ (github.event_name == 'PUSH' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#;
const VARS_EQ: &str = r#"${{ (vars.USE_POOL == 'true' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#;
const VARS_NE: &str = r#"${{ (vars.LOCK_CLEAN_ROOM != 'false' && fromJSON('["self-hosted","clean-room","X64"]')) || fromJSON('["self-hosted","tier2","X64"]') }}"#;
const EMPTY_FIRST: &str =
    r#"${{ fromJSON('[]') || fromJSON('["self-hosted","clean-room","X64"]') }}"#;

/// One workflow with a single job guarded by `cond`: a clean-room job calling a remote reusable.
fn guarded_remote_yml(trigger: &str, cond: &str) -> String {
    format!(
        "on:\n  {trigger}:\njobs:\n  guard:\n    if: {cond}\n    runs-on: [self-hosted, clean-room, X64]\n    uses: {REMOTE}\n"
    )
}

// Finding 1: `never_on_pr` must not skip the allowlist check, on either PR-class trigger.
#[test]
fn pull_request_target_guard_does_not_hide_unlisted_remote() {
    let mut f = good();
    f.push((
        "target.yml",
        guarded_remote_yml("pull_request_target", "github.event_name != 'pull_request'"),
    ));
    assert_fail(&f, "calls an unlisted remote reusable workflow");
}

#[test]
fn pull_request_guard_does_not_hide_unlisted_remote() {
    let mut f = good();
    f.push((
        "pr.yml",
        guarded_remote_yml("pull_request", "github.event_name != 'pull_request'"),
    ));
    assert_fail(&f, "calls an unlisted remote reusable workflow");
}

// Finding 2: `==` on strings is case-insensitive, as in GitHub.
#[test]
fn case_variant_event_literal_is_equal_so_release_routes_off_clean_room_fails() {
    let mut f = good();
    f[3].1 = release_yml(CASE_PUSH, CLEAN);
    assert_fail(
        &f,
        "release job lost clean-room: release.yml build-binaries",
    );
}

#[test]
fn case_variant_event_literal_in_if_does_not_hide_unlisted_remote() {
    let mut f = good();
    f.push((
        "pr.yml",
        guarded_remote_yml("pull_request", "github.event_name == 'PULL_REQUEST'"),
    ));
    assert_fail(&f, "calls an unlisted remote reusable workflow");
}

// Finding 2: every array is truthy, `[]` included. An empty label set names no runner: refused.
#[test]
fn empty_array_is_truthy_and_names_no_runner_fails() {
    let mut f = good();
    f[3].1 = release_yml(EMPTY_FIRST, CLEAN);
    assert_fail(&f, "names no runner");
}

// Finding 2: an unknown `vars.*` is enumerated against every literal it is compared with.
#[test]
fn vars_equal_to_literal_is_explored_so_release_routes_off_clean_room_fails() {
    let mut f = good();
    f[3].1 = release_yml(VARS_EQ, CLEAN);
    assert_fail(
        &f,
        "release job lost clean-room: release.yml build-binaries",
    );
}

#[test]
fn vars_not_equal_to_literal_is_explored_so_release_routes_off_clean_room_fails() {
    let mut f = good();
    f[3].1 = release_yml(VARS_NE, CLEAN);
    assert_fail(
        &f,
        "release job lost clean-room: release.yml build-binaries",
    );
}

// Finding 3: `include: []` enumerates zero legs; that is a defect, never a silent pass.
#[test]
fn matrix_include_empty_fails() {
    let mut f = good();
    f[3].1 = release_yml(
        "${{ matrix.runner }}\n    strategy:\n      matrix:\n        include: []",
        CLEAN,
    );
    assert_fail(&f, "no runner legs");
}

// Finding 3: a top-level `runner` dimension is a leg of its own, not ignored.
#[test]
fn matrix_top_level_runner_dimension_is_enumerated() {
    let mut f = good();
    f[3].1 = release_yml(
        "${{ matrix.runner }}\n    strategy:\n      matrix:\n        runner: [[self-hosted, tier2, X64]]\n        include:\n          - runner: [self-hosted, clean-room, X64]",
        CLEAN,
    );
    assert_fail(
        &f,
        "release job lost clean-room: release.yml build-binaries",
    );
}

// Finding 4: a scalar runs-on with `${{` that is not one whole expression is refused.
#[test]
fn embedded_expression_in_pr_runs_on_is_refused() {
    let mut f = good();
    f[1].1 = workflow(PR_TRIGGER, &[("clippy", "ubuntu-${{ matrix.v }}")]);
    assert_fail(&f, "cannot be evaluated");
}

#[test]
fn embedded_expression_in_release_runs_on_is_refused() {
    let mut f = good();
    f[3].1 = release_yml("self-hosted-${{ inputs.pool }}", CLEAN);
    assert_fail(&f, "cannot be evaluated");
}

// Finding 3/4 class: an empty plain label list names no runner, so it cannot pass.
#[test]
fn empty_plain_runs_on_list_is_refused() {
    let mut f = good();
    f[1].1 = workflow(PR_TRIGGER, &[("clippy", "[]")]);
    assert_fail(&f, "names no runner");
}
