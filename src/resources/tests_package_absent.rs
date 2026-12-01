//! #1457: a package declared `state: absent` is checked as NOT installed.
use super::package_check::check_script;
use super::tests_package::make_apt_resource;
use crate::core::types::Resource;

fn absent_apt_resource(packages: &[&str]) -> Resource {
    let mut r = make_apt_resource(packages);
    r.state = Some("absent".to_string());
    r
}

/// Run `script` under `sh` with a fake `dpkg` that prints `listing`. The fake
/// is a shell function, so nothing is written to disk.
fn run_with_dpkg_listing(script: &str, listing: &str) -> std::process::Output {
    let body = format!("dpkg() {{ printf '%s\\n' '{listing}'; }}\n{script}");
    std::process::Command::new("sh")
        .arg("-c")
        .arg(&body)
        .output()
        .unwrap()
}

/// #1457: an absent apt package asserts absence, not presence.
#[test]
fn check_absent_apt_package_asserts_not_installed() {
    let script = check_script(&absent_apt_resource(&["curl"]));
    assert!(script.contains("absent:curl"), "{script}");
    assert!(!script.contains("missing:curl"), "{script}");
    // dpkg reports nothing: the package is gone, so the check converges.
    let out = run_with_dpkg_listing(&script, "");
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("absent:curl"));
}

/// #1457: an absent apt package that is still installed diverges.
#[test]
fn check_absent_apt_package_installed_diverges() {
    let script = check_script(&absent_apt_resource(&["curl"]));
    let out = run_with_dpkg_listing(&script, "ii  curl 7.88 amd64");
    assert_ne!(out.status.code(), Some(0), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("present:curl"));
}
