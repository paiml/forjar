//! #1326: uv pinned-version check and state (split out of tests_package.rs for the 500-line gate).
use super::package::state_query_script;
use super::package_check::check_script;
use super::tests_package::make_apt_resource;
use crate::core::types::Resource;

fn uv_resource(version: Option<&str>) -> Resource {
    let mut r = make_apt_resource(&["check-jsonschema"]);
    r.provider = Some("uv".to_string());
    r.version = version.map(str::to_string);
    r
}

/// Run `script` under `sh` with a fake `uv` that prints `listing` (lines are
/// separated by `\n`). The fake is a shell function, not a file on PATH: nothing
/// is written to disk, so there is no temp path to clean up and no
/// "Text file busy" race between parallel tests.
fn run_with_uv_listing(script: &str, listing: &str) -> std::process::Output {
    let body = format!("uv() {{ printf '%s\\n' '{listing}'; }}\n{script}");
    std::process::Command::new("sh")
        .arg("-c")
        .arg(&body)
        .output()
        .unwrap()
}

fn check_exit(version: &str, listing: &str) -> i32 {
    let script = check_script(&uv_resource(Some(version)));
    run_with_uv_listing(&script, listing)
        .status
        .code()
        .unwrap_or(-1)
}

/// #1326: a pinned uv version is verified by the check, not just presence.
#[test]
fn test_fj1326_uv_pinned_version_is_checked() {
    let script = check_script(&uv_resource(Some("0.38.0")));
    assert_ne!(
        run_with_uv_listing(&script, "check-jsonschema v0.37.0")
            .status
            .code(),
        Some(0),
        "wrong version must not pass:\n{script}"
    );
    assert_eq!(
        run_with_uv_listing(&script, "check-jsonschema v0.38.0")
            .status
            .code(),
        Some(0),
        "pinned version must pass:\n{script}"
    );
}

/// The check must accept every spelling the install (`uv tool install p==v`)
/// accepts for the same version, or a valid pin can never converge.
#[test]
fn test_fj1326_uv_pin_equivalent_spellings_converge() {
    assert_eq!(check_exit("0.38.0", "check-jsonschema v0.38"), 0);
    assert_eq!(check_exit("v0.38.0", "check-jsonschema v0.38.0"), 0);
    assert_eq!(check_exit("1.0", "check-jsonschema v1.0.0"), 0);
}

/// A longer or different version, or a longer package name, must not match.
#[test]
fn test_fj1326_uv_pin_is_exact() {
    assert_ne!(check_exit("0.38.0", "check-jsonschema v0.38.01"), 0);
    assert_ne!(check_exit("0.38.0", "check-jsonschema-x v0.38.0"), 0);
    assert_ne!(check_exit("0.38.0", "check-jsonschema v0.38.0.1"), 0);
}

/// `0.38.*` is what `uv tool install p==0.38.*` accepts: any 0.38.x passes.
#[test]
fn test_fj1326_uv_pin_wildcard() {
    assert_eq!(check_exit("0.38.*", "check-jsonschema v0.38.3"), 0);
    assert_ne!(check_exit("0.38.*", "check-jsonschema v0.39.0"), 0);
    assert_ne!(check_exit("0.38.*", "check-jsonschema v0.380.0"), 0);
}

/// A wildcard whose prefix ends in `.0` is significant: `1.0.*` is 1.0.x,
/// not 1. Zeros must not be stripped from the prefix (review B1).
#[test]
fn test_fj1326_uv_pin_wildcard_zero_prefix_is_exact() {
    assert_ne!(check_exit("1.0.*", "check-jsonschema v1.9.3"), 0);
    assert_ne!(check_exit("1.0.*", "check-jsonschema v2.0.0"), 0);
    assert_ne!(check_exit("1.0.0.*", "check-jsonschema v1.5"), 0);
    assert_eq!(check_exit("1.0.*", "check-jsonschema v1.0.4"), 0);
    assert_eq!(check_exit("1.0.*", "check-jsonschema v1.0"), 0);
    assert_eq!(check_exit("1.0.0.*", "check-jsonschema v1.0.0.9"), 0);
}

/// The state query must report the installed version, so a version drift
/// changes the query output.
#[test]
fn test_fj1326_uv_pinned_state_reports_version() {
    let script = state_query_script(&uv_resource(Some("0.38.0")));
    let out = run_with_uv_listing(&script, "check-jsonschema v0.37.0");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("check-jsonschema=v0.37.0"),
        "state must carry the installed version, got: {stdout}"
    );
    let missing = run_with_uv_listing(&script, "other v1.0.0");
    assert!(
        String::from_utf8_lossy(&missing.stdout).contains("check-jsonschema=MISSING"),
        "absent package must report MISSING"
    );
}

/// #1458: an unpinned uv check must match the whole tool name. A longer
/// installed name (`ruff-lsp`) must not count as `ruff`, in either the check
/// or the state query.
#[test]
fn unpinned_uv_check_does_not_match_a_longer_name() {
    let mut r = uv_resource(None);
    r.packages = vec!["ruff".to_string()];
    let listing = "ruff-lsp v0.0.1";

    let check = check_script(&r);
    let out = run_with_uv_listing(&check, listing);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_ne!(out.status.code(), Some(0), "prefix must not pass:\n{check}");
    assert!(
        stdout.contains("missing:ruff"),
        "check must report missing:ruff, got: {stdout}"
    );

    let state = state_query_script(&r);
    let state_out = run_with_uv_listing(&state, listing);
    assert!(
        String::from_utf8_lossy(&state_out.stdout).contains("ruff=MISSING"),
        "state must report ruff=MISSING, got: {}",
        String::from_utf8_lossy(&state_out.stdout)
    );
}

/// #1458: the exact unpinned name still converges.
#[test]
fn unpinned_uv_check_matches_exact_name() {
    let mut r = uv_resource(None);
    r.packages = vec!["ruff".to_string()];
    let check = check_script(&r);
    assert_eq!(
        run_with_uv_listing(&check, "ruff v0.0.1").status.code(),
        Some(0)
    );
}
