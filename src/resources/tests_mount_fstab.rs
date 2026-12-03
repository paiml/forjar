//! #1523: the generated fstab rewrite, executed against a temp fstab. The mount
//! path is data: it must never become awk or shell code, and a path holding a
//! quote, backslash or space must match its own line and no other.

use super::mount::apply_script;
use super::tests_mount::make_mount_resource;
use std::path::Path;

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
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::read_to_string(&file).expect("read fstab")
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
