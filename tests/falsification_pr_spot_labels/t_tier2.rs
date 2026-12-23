//! Falsifiers: PR-routing canonical forms. A pull_request job lands on the general
//! pool (`tier2`), never on clean-room; a push run keeps clean-room. The retired three-way form,
//! with its variable switch to burst labels, is a planted mistake.

use crate::*;

/// The canonical form before ORDER 146 PR routing: a pull_request event with the opt-in unset
/// reached clean-room.
pub(crate) const OLD_PS: &str = "${{ (github.event_name == 'pull_request' && vars.PR_SPOT_OPTIN == '1') && fromJSON('[\"self-hosted\",\"burst-x64\",\"burst-public\"]') || fromJSON('[\"self-hosted\",\"clean-room\",\"X64\"]') }}";

/// The `lint.yml` file-health form before ORDER 146 PR routing.
pub(crate) const OLD_BU_LINT: &str = "${{ (github.event_name == 'pull_request' && vars.BURST_OPTIN == '1') && fromJSON('[\"self-hosted\",\"burst-x64\"]') || fromJSON('[\"self-hosted\",\"clean-room\"]') }}";

/// The retired three-way form of the `ci.yml` jobs.
pub(crate) const OPTIN_PS: &str = "${{ (github.event_name == 'pull_request' && vars.PR_SPOT_OPTIN == '1') && fromJSON('[\"self-hosted\",\"burst-x64\",\"burst-public\"]') || (github.event_name == 'pull_request') && fromJSON('[\"self-hosted\",\"tier2\",\"X64\"]') || fromJSON('[\"self-hosted\",\"clean-room\",\"X64\"]') }}";

/// The retired three-way form of `lint.yml` file-health.
pub(crate) const OPTIN_BU_LINT: &str = "${{ (github.event_name == 'pull_request' && vars.BURST_OPTIN == '1') && fromJSON('[\"self-hosted\",\"burst-x64\"]') || (github.event_name == 'pull_request') && fromJSON('[\"self-hosted\",\"tier2\"]') || fromJSON('[\"self-hosted\",\"clean-room\"]') }}";

/// Each pinned job refuses the retired switch, the switch under another variable name, a plain
/// burst label and the clean-room list on a pull request.
#[test]
fn every_pinned_job_refuses_the_retired_switch_and_any_other_route() {
    const PLAIN_BURST: &str = "[self-hosted, burst-x64]";
    const CLEAN: &str = "[self-hosted, clean-room, X64]";
    let renamed = OPTIN_PS.replace("PR_SPOT_OPTIN", "OTHER_SWITCH");
    for job in [
        "lockfile",
        "examples-validate",
        "no-default-features",
        "doctests",
        "dogfood-surface",
        "dogfood-guards",
    ] {
        for bad in [OPTIN_PS, &renamed, PLAIN_BURST, CLEAN] {
            red_why("pinned-ci", &job_mut(job, PS, bad), "canonical");
        }
    }
    let lint = fs::read_to_string(repo().join(".github/workflows/lint.yml")).unwrap();
    let renamed = OPTIN_BU_LINT.replace("BURST_OPTIN", "OTHER_SWITCH");
    for bad in [OPTIN_BU_LINT, &renamed, PLAIN_BURST, CLEAN] {
        let m = lint.replace(BU_LINT, bad);
        assert_ne!(lint, m, "mutation must apply");
        let d = scratch("pinned-lint", &ci_text());
        fs::write(d.join("lint.yml"), m).unwrap();
        let why = judge(&d, &expected_canary()).unwrap_err();
        assert!(
            why.iter().any(|w| w.contains("canonical")),
            "{bad}: {why:?}"
        );
    }
}

/// The old form is refused: a ci.yml carrying it in place of the canonical form fails the guard.
#[test]
fn old_clean_room_fallback_form_is_refused() {
    let old = ci_text().replace(PS, OLD_PS);
    assert!(old.contains(OLD_PS), "mutation must apply");
    assert!(!guard(&scratch("tier2-old-ps", &old)));
}

#[test]
fn old_lint_file_health_fallback_form_is_refused() {
    let lint = fs::read_to_string(repo().join(".github/workflows/lint.yml")).unwrap();
    let old = lint.replace(BU_LINT, OLD_BU_LINT);
    assert!(old.contains(OLD_BU_LINT), "mutation must apply");
    let d = scratch("tier2-old-lint", &ci_text());
    fs::write(d.join("lint.yml"), old).unwrap();
    assert!(!guard(&d));
}

/// Every canonical form carries the tier2 arm, gated on a pull_request event.
#[test]
fn canonical_forms_route_pull_request_to_tier2() {
    assert!(PS.contains("(github.event_name == 'pull_request') && fromJSON('[\"self-hosted\",\"tier2\",\"X64\"]')"), "{PS}");
    assert!(
        BU_LINT.contains(
            "(github.event_name == 'pull_request') && fromJSON('[\"self-hosted\",\"tier2\"]')"
        ),
        "{BU_LINT}"
    );
}

/// The workflows carry no old form left anywhere.
#[test]
fn no_old_canonical_form_left_in_the_tree() {
    let lint = fs::read_to_string(repo().join(".github/workflows/lint.yml")).unwrap();
    for old in [OLD_PS, OPTIN_PS] {
        assert!(!ci_text().contains(old), "ci.yml still has {old}");
    }
    for old in [OLD_BU_LINT, OPTIN_BU_LINT] {
        assert!(!lint.contains(old), "lint.yml still has {old}");
    }
}
