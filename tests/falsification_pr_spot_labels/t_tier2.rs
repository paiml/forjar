//! Falsifiers: PR-routing canonical forms (ORDER 146). A pull_request job with its opt-in unset
//! lands on the general pool (`tier2`), never on clean-room; a push run keeps clean-room. The
//! three-way shape is: opt-in on a pull_request event -> burst; any other pull_request event ->
//! tier2; every other event -> clean-room.

use crate::*;

/// The canonical form before ORDER 146 PR routing: a pull_request event with the opt-in unset
/// reached clean-room.
pub(crate) const OLD_PS: &str = "${{ (github.event_name == 'pull_request' && vars.PR_SPOT_OPTIN == '1') && fromJSON('[\"self-hosted\",\"burst-x64\",\"burst-public\"]') || fromJSON('[\"self-hosted\",\"clean-room\",\"X64\"]') }}";

/// The `lint.yml` file-health form before ORDER 146 PR routing.
pub(crate) const OLD_BU_LINT: &str = "${{ (github.event_name == 'pull_request' && vars.BURST_OPTIN == '1') && fromJSON('[\"self-hosted\",\"burst-x64\"]') || fromJSON('[\"self-hosted\",\"clean-room\"]') }}";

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
    for c in [PS, BU] {
        assert!(c.contains("(github.event_name == 'pull_request') && fromJSON('[\"self-hosted\",\"tier2\",\"X64\"]')"), "{c}");
    }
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
    assert!(
        !ci_text().contains(OLD_PS),
        "ci.yml still has the clean-room fallback on pull_request"
    );
    let lint = fs::read_to_string(repo().join(".github/workflows/lint.yml")).unwrap();
    assert!(
        !lint.contains(OLD_BU_LINT),
        "lint.yml still has the clean-room fallback on pull_request"
    );
}
