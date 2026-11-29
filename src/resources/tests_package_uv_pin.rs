//! #1326: uv pinned-version check (split out of tests_package.rs for the 500-line gate).
use super::package_check::check_script;
use super::tests_package::make_apt_resource;

/// #1326: a pinned uv version is verified by the check, not just presence.
/// A fake `uv` on PATH prints the listing; the wrong version must fail.
#[test]
fn test_fj1326_uv_pinned_version_is_checked() {
    let mut r = make_apt_resource(&["check-jsonschema"]);
    r.provider = Some("uv".to_string());
    r.version = Some("0.38.0".to_string());
    let script = check_script(&r);
    let dir = std::env::temp_dir().join(format!("fj1326-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let uv = dir.join("uv");
    let run = |listing: &str| -> i32 {
        std::fs::write(&uv, format!("#!/bin/sh\nprintf '%s\\n' '{listing}'\n")).unwrap();
        std::process::Command::new("chmod")
            .arg("0755")
            .arg(&uv)
            .status()
            .unwrap();
        let path = format!(
            "{}:{}",
            dir.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        std::process::Command::new("sh")
            .arg("-c")
            .arg(&script)
            .env("PATH", path)
            .output()
            .unwrap()
            .status
            .code()
            .unwrap_or(-1)
    };
    assert_ne!(
        run("check-jsonschema v0.37.0"),
        0,
        "wrong version must not pass:\n{script}"
    );
    assert_eq!(
        run("check-jsonschema v0.38.0"),
        0,
        "pinned version must pass:\n{script}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
