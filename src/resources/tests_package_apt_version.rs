//! #1703: apt present with a declared version (split out of tests_package.rs for the 500-line gate).
use super::package::*;
use super::tests_package::make_apt_resource;

/// apt present with a declared version: the installed version is read and
/// compared, not only the package name (forjar: apt version drift).
#[test]
fn apt_present_with_version_checks_the_installed_version() {
    let mut r = make_apt_resource(&["tmux"]);
    r.version = Some("3.2a-4ubuntu0.3".to_string());
    let s = apply_script(&r);
    assert!(s.contains(r#"dpkg-query -W -f='${Version}' "$pkg""#), "{s}");
    assert!(s.contains("= '3.2a-4ubuntu0.3' ]"), "{s}");
    let post = s.split("# Postcondition").nth(1).expect("postcondition");
    assert!(post.contains("[ \"$got\" = '3.2a-4ubuntu0.3' ]"), "{post}");
    assert!(post.contains("exit 1"), "{post}");
}

/// Without a declared version the apt present script differs from the text the
/// function produced before the version check was added in two places: the
/// postcondition names an uninstalled package instead of exiting silently, and grep
/// reads all of the `dpkg -l` output.
#[test]
fn apt_present_without_version_is_unchanged() {
    let r = make_apt_resource(&["tmux"]);
    let expected = "set -euo pipefail\nNEED_INSTALL=0\nfor pkg in 'tmux'; do\n\
dpkg -l \"$pkg\" 2>/dev/null | grep '^[hi]i ' >/dev/null || NEED_INSTALL=1\ndone\n\
if [ \"$NEED_INSTALL\" = \"1\" ]; then\nif [ \"$(id -u)\" -ne 0 ]; then\n\
sudo apt-get update -qq\nDEBIAN_FRONTEND=noninteractive sudo apt-get install -y -qq 'tmux'\n\
else\napt-get update -qq\nDEBIAN_FRONTEND=noninteractive apt-get install -y -qq 'tmux'\n\
fi\nfi\n# Postcondition: all packages installed\nfor pkg in 'tmux'; do\n\
if ! dpkg -l \"$pkg\" 2>/dev/null | grep '^[hi]i ' >/dev/null; then echo \"forjar: $pkg is not installed\" >&2; exit 1; fi\ndone";
    assert_eq!(apply_script(&r), expected);
}
