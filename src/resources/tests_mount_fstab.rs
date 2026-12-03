//! #1523: the generated fstab rewrite, executed against a temp fstab. The mount
//! path is data: it must never become awk or shell code, and a path holding a
//! quote, backslash or space must match its own line and no other.

use super::mount::apply_script;
use super::tests_mount::make_mount_resource;
use std::path::Path;
use std::process::Output;

/// Shell functions shadowing every host-touching command the script calls.
const STUBS: &str = "mountpoint() { return 1; }\n\
                     mkdir() { :; }\n\
                     mount() { :; }\n\
                     umount() { :; }\n\
                     systemctl() { :; }\n\
                     findmnt() { case \"$3\" in SOURCE) echo nas:/export ;; *) echo nfs ;; esac; }\n";

const SIBLING: &str = "/dev/sdc1 /mnt/keep ext4 defaults 0 0";

/// Run the `state` apply script for `target` over `fstab`; return the new file.
fn run(dir: &Path, state: &str, target: &str, fstab: &str) -> String {
    let (out, left) = exec(dir, state, target, fstab);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    left
}

/// Execute the script; return the process output and the resulting fstab.
fn exec(dir: &Path, state: &str, target: &str, fstab: &str) -> (Output, String) {
    let file = dir.join("fstab");
    std::fs::write(&file, fstab).expect("write fstab");
    let mut r = make_mount_resource();
    r.path = Some(target.to_string());
    r.source = Some("nas:/export".to_string());
    r.fs_type = Some("nfs".to_string());
    r.options = Some("rw".to_string());
    r.state = Some(state.to_string());
    // The placeholder is swapped in first and expanded by the shell, so the
    // temp path is never spliced into the script text.
    let script = apply_script(&r).replace("/etc/fstab", "\"$FSTAB_UNDER_TEST\"");
    assert!(!script.contains("/etc/fstab"), "never the real fstab");
    let out = std::process::Command::new("bash")
        .arg("-c")
        .arg(format!("{STUBS}{script}"))
        .env("FSTAB_UNDER_TEST", &file)
        .current_dir(dir)
        .output()
        .expect("bash");
    let left = std::fs::read_to_string(&file).expect("read fstab");
    (out, left)
}

/// `absent` drops the line for `target` (spelled `field` in fstab) and only it.
fn assert_absent_drops(target: &str, field: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let fstab = format!("nas:/export {field} nfs rw 0 0\n{SIBLING}\n");
    let left = run(dir.path(), "absent", target, &fstab);
    assert_eq!(left, format!("{SIBLING}\n"), "target {target:?}");
}

/// `mounted` replaces a stale line for `target` with one declared line, and a
/// second apply leaves the file alone.
fn assert_mounted_rewrites(target: &str, field: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let stale = format!("old:/export {field} nfs rw 0 0\n{SIBLING}\n");
    let want = format!("{SIBLING}\nnas:/export {field} nfs rw 0 0\n");
    let once = run(dir.path(), "mounted", target, &stale);
    assert_eq!(once, want, "target {target:?}");
    assert_eq!(run(dir.path(), "mounted", target, &once), want);
}

/// A relative marker: the script runs with the temp dir as its cwd.
const INJECTION: &str = "/mnt/x\" || system(\"touch INJECTED_MARKER\") || \"";
const INJECTION_FIELD: &str =
    "/mnt/x\"\\040||\\040system(\"touch\\040INJECTED_MARKER\")\\040||\\040\"";

#[test]
fn mount_fstab_quote_path_is_data_not_awk_code() {
    for state in ["absent", "mounted"] {
        let dir = tempfile::tempdir().expect("tempdir");
        let fstab = format!("old:/export {INJECTION_FIELD} nfs rw 0 0\n{SIBLING}\n");
        let left = run(dir.path(), state, INJECTION, &fstab);
        assert!(
            !dir.path().join("INJECTED_MARKER").exists(),
            "{state}: the mount path ran as code"
        );
        assert!(!left.contains("old:/export"), "{state}: {left}");
        assert!(left.contains(SIBLING), "{state}: {left}");
    }
    assert_absent_drops("/mnt/y\"z", "/mnt/y\"z");
    assert_mounted_rewrites("/mnt/y\"z", "/mnt/y\"z");
}

#[test]
fn mount_fstab_backslash_path_matches_its_line() {
    // Verbatim, as earlier releases wrote it, and as fstab(5) escapes it.
    assert_absent_drops("/mnt/a\\b", "/mnt/a\\b");
    assert_absent_drops("/mnt/a\\b", "/mnt/a\\134b");
    assert_mounted_rewrites("/mnt/a\\b", "/mnt/a\\134b");
}

#[test]
fn mount_fstab_space_path_is_one_field() {
    assert_absent_drops("/mnt/my share", "/mnt/my\\040share");
    assert_mounted_rewrites("/mnt/my share", "/mnt/my\\040share");
}

#[test]
fn mount_fstab_tab_path_is_one_field() {
    assert_absent_drops("/mnt/a\tb", "/mnt/a\\011b");
    assert_mounted_rewrites("/mnt/a\tb", "/mnt/a\\011b");
}

/// A literal `\040` in a path is not a space: the entry for `/mnt/a b`, which
/// fstab spells with those same bytes, is another path and stays.
#[test]
fn mount_fstab_literal_octal_path_spares_the_decoded_path() {
    let other = "nas:/other /mnt/a\\040b nfs rw 0 0";
    let own = "/mnt/a\\134040b";
    for state in ["absent", "mounted"] {
        let dir = tempfile::tempdir().expect("tempdir");
        let fstab = format!("{other}\nold:/export {own} nfs rw 0 0\n");
        let left = run(dir.path(), state, "/mnt/a\\040b", &fstab);
        assert!(left.contains(other), "{state}: {left}");
        assert!(!left.contains("old:/export"), "{state}: {left}");
    }
}

/// Shell quoting strips a newline or other control character, which would act on
/// a DIFFERENT path. Such a path is refused, loudly, and fstab is not touched.
#[test]
fn mount_fstab_control_character_path_is_refused() {
    let fstab = format!("nas:/export /mnt/ab nfs rw 0 0\n{SIBLING}\n");
    for target in ["/mnt/a\nb", "/mnt/a\rb", "/mnt/a\u{1}b"] {
        for state in ["absent", "mounted", "unmounted"] {
            let dir = tempfile::tempdir().expect("tempdir");
            let (out, left) = exec(dir.path(), state, target, &fstab);
            assert!(!out.status.success(), "{state} {target:?} must fail");
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(err.contains("control character"), "{err}");
            assert_eq!(left, fstab, "{state} {target:?}");
        }
    }
}

#[test]
fn mount_fstab_control_character_path_fails_validation() {
    let yaml = "version: \"1.0\"\nname: t\nmachines:\n  m1:\n    hostname: m1\n    addr: 127.0.0.1\n\
                resources:\n  share:\n    type: mount\n    machine: m1\n    source: nas:/export\n    \
                path: \"/mnt/a\\nb\"\n";
    let config = crate::core::parser::parse_config(yaml).expect("parse");
    let errors = crate::core::parser::validate_config(&config);
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("control character")),
        "{errors:?}"
    );
}
