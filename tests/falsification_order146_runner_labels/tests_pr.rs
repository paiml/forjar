use super::*;

// ORDER 146 PR routing (re-added after the #1664 revert). A pull_request job never reaches
// clean-room; a PR job moved to a pool keeps clean-room on push. Each test was RED before the
// checker rules came back.

/// ci.yml's canonical PR-routing form: opt-in -> burst; any other pull_request event -> tier2;
/// every other event -> clean-room.
const THREE_WAY: &str = r#"${{ (github.event_name == 'pull_request' && vars.PR_SPOT_OPTIN == '1') && fromJSON('["self-hosted","burst-x64","burst-public"]') || (github.event_name == 'pull_request') && fromJSON('["self-hosted","tier2","X64"]') || fromJSON('["self-hosted","clean-room","X64"]') }}"#;

/// The form before the three-way change: a pull_request event with the opt-in unset reached clean-room.
const OLD_FORM: &str = r#"${{ (github.event_name == 'pull_request' && vars.PR_SPOT_OPTIN == '1') && fromJSON('["self-hosted","burst-x64","burst-public"]') || fromJSON('["self-hosted","clean-room","X64"]') }}"#;

/// A pull_request workflow with one job `check` on `runs_on`.
fn pr_with(runs_on: &str) -> Files {
    let mut f = good();
    f.push(("pr.yml", workflow(PR_TRIGGER, &[("check", runs_on)])));
    f
}

const CAN_REACH: &str = "can reach clean-room on a pull_request event";

#[test]
fn pr_job_on_static_clean_room_fails() {
    assert_fail(&pr_with(CLEAN), CAN_REACH);
}

#[test]
fn pr_job_on_old_fallback_form_fails() {
    assert_fail(&pr_with(OLD_FORM), CAN_REACH);
}

#[test]
fn pr_job_falling_back_to_clean_room_on_pr_fails() {
    const FALLBACK: &str = r#"${{ (github.event_name == 'push' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","clean-room","X64"]') }}"#;
    assert_fail(&pr_with(FALLBACK), CAN_REACH);
}

/// Push and schedule may move with a PR job (operator ruling): a pool on push is not a defect.
#[test]
fn pr_job_moved_to_pool_may_move_on_push() {
    const MOVED_ALSO_ON_PUSH: &str = r#"${{ (github.event_name == 'pull_request' && fromJSON('["self-hosted","tier2","X64"]')) || fromJSON('["self-hosted","tier2","X64"]') }}"#;
    assert_pass(&pr_with(MOVED_ALSO_ON_PUSH));
}

/// A workflow `file` on `trigger` with one clean-room job `guard` whose `if:` is `cond`.
fn guarded(file: &'static str, trigger: &str, cond: &str) -> Files {
    let mut f = good();
    f.push((
        file,
        format!(
            "on:\n{trigger}jobs:\n  guard:\n    if: {cond}\n    runs-on: {CLEAN}\n    steps:\n      - run: echo ok\n"
        ),
    ));
    f
}

const PR_ON: &str = "  pull_request:\n";
const TARGET_ON: &str = "  pull_request_target:\n";

/// An `if:` or-ed at the top level is true on a pull_request event too: the job is checked.
#[test]
fn or_ed_never_on_pr_guard_is_checked() {
    let f = guarded(
        "pr.yml",
        PR_ON,
        "github.event_name != 'pull_request' || vars.X == '1'",
    );
    assert_fail(&f, CAN_REACH);
}

/// A pull_request_target workflow never has its PR-routing check skipped by an `if:`.
#[test]
fn never_on_pr_guard_on_pull_request_target_is_checked() {
    let f = guarded(
        "target.yml",
        TARGET_ON,
        "github.event_name != 'pull_request'",
    );
    assert_fail(&f, CAN_REACH);
}

/// The comparison as the first top-level `&&` conjunct provably excludes PR events: skipped.
#[test]
fn and_joined_never_on_pr_guard_is_skipped() {
    let f = guarded(
        "pr.yml",
        PR_ON,
        "github.event_name != 'pull_request' && needs.classify.outputs.roadmaps == 'true'",
    );
    assert_pass(&f);
}

#[test]
fn pr_job_routed_to_tier2_passes() {
    assert_pass(&pr_with(TIER2_EXPR));
}

#[test]
fn three_way_form_passes_as_a_pr_job() {
    assert_pass(&pr_with(THREE_WAY));
}

/// The canonical form on a pull_request event never reaches clean-room (the opt-in unset gives
/// tier2), and a push event keeps clean-room.
#[test]
fn three_way_form_pr_unset_is_tier2_and_push_is_clean_room() {
    let pr = outcomes(THREE_WAY, "pull_request").unwrap();
    assert!(
        pr.iter().all(|l| !l.iter().any(|x| x == CLEAN_ROOM)),
        "{pr:?}"
    );
    assert!(pr.iter().any(|l| l.iter().any(|x| x == "tier2")), "{pr:?}");
    let push = outcomes(THREE_WAY, "push").unwrap();
    assert!(
        push.iter().all(|l| l.iter().any(|x| x == CLEAN_ROOM)),
        "{push:?}"
    );
}

/// GitHub evaluates an `if:` that mixes plain text with `${{ }}` as string interpolation, and a
/// non-empty string is truthy: this job runs on pull_request, so it must be checked (agy lane, 1670).
#[test]
fn mixed_plain_and_expression_never_on_pr_guard_is_checked() {
    let f = guarded(
        "pr.yml",
        PR_ON,
        "github.event_name != 'pull_request' && ${{ needs.classify.outputs.code == 'true' }}",
    );
    assert_fail(&f, CAN_REACH);
}

/// Two `${{ }}` blocks interpolate to a non-empty string on pull_request: the job is checked.
#[test]
fn two_expression_blocks_never_on_pr_guard_is_checked() {
    let f = guarded(
        "pr.yml",
        PR_ON,
        "${{ github.event_name != 'pull_request' && needs.a.outputs.x == '1' }} && ${{ needs.b.outputs.y == '2' }}",
    );
    assert_fail(&f, CAN_REACH);
}

/// A PR-excluded job keeps its structural runs-on refusals: only the PR label check is skipped.
#[test]
fn never_on_pr_guard_still_refuses_unevaluable_runs_on() {
    let mut f = good();
    f.push((
        "pr.yml",
        format!(
            "on:\n{PR_ON}jobs:\n  guard:\n    if: github.event_name != 'pull_request'\n    runs-on: ${{{{ fromJSON('[\"self-hosted\"]') }}}} extra\n    steps:\n      - run: echo ok\n"
        ),
    ));
    assert_fail(&f, "not one whole expression");
}
