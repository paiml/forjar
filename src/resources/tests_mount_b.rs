#![allow(unused_imports)]
use super::mount::*;
use super::tests_mount::make_mount_resource;
use crate::core::types::{MachineTarget, Resource, ResourceType};

#[test]
fn test_fj132_state_query_mounted_branch() {
    // state_query_script should have both mounted and unmounted branches
    let r = make_mount_resource();
    let script = state_query_script(&r);
    assert!(script.contains("mountpoint -q"), "should check if mounted");
    assert!(
        script.contains("findmnt"),
        "should use findmnt for mounted info"
    );
    assert!(
        script.contains("UNMOUNTED"),
        "should have unmounted fallback"
    );
}

#[test]
fn test_fj132_apply_unmounted_conditional() {
    // unmounted state should check mountpoint before unmounting
    let mut r = make_mount_resource();
    r.state = Some("unmounted".to_string());
    let script = apply_script(&r);
    assert!(script.contains("umount"), "should attempt umount");
    assert!(!script.contains("mount -t"), "should not attempt mounting");
}

#[test]
fn test_fj132_fstab_grep_idempotency() {
    // mounted state should grep fstab before appending
    let r = make_mount_resource();
    let script = apply_script(&r);
    assert!(
        script.contains("grep -qxF") || script.contains("awk"),
        "fstab convergence must compare the declared LINE, not the path"
    );
    assert!(script.contains("/etc/fstab"), "should reference fstab");
}

#[test]
fn test_fj132_check_script_idempotent() {
    let r = make_mount_resource();
    let s1 = check_script(&r);
    let s2 = check_script(&r);
    assert_eq!(s1, s2, "check_script must be idempotent");
}

#[test]
fn test_fj132_apply_nfs_mount() {
    // NFS mounts should use the nfs fstype
    let mut r = make_mount_resource();
    r.source = Some("192.168.1.10:/exports/data".to_string());
    r.fs_type = Some("nfs".to_string());
    r.options = Some("rw,soft,intr".to_string());
    let script = apply_script(&r);
    assert!(script.contains("mount -t 'nfs'"));
    assert!(script.contains("'rw,soft,intr'"));
    assert!(script.contains("192.168.1.10:/exports/data"));
}

// ── FJ-036: Mount resource handler tests ────────────────────

#[test]
fn test_fj036_mount_apply_creates_mountpoint() {
    let mut r = make_mount_resource();
    r.path = Some("/data/warehouse".to_string());
    r.source = Some("10.0.0.1:/exports/warehouse".to_string());
    let script = apply_script(&r);
    assert!(
        script.contains("mkdir -p '/data/warehouse'"),
        "apply must create the mountpoint directory before mounting"
    );
    let mkdir_idx = script.find("mkdir -p '/data/warehouse'").unwrap();
    let mount_idx = script.find("mount -t").unwrap();
    assert!(
        mkdir_idx < mount_idx,
        "mkdir must precede mount command in the script"
    );
}

#[test]
fn test_fj036_mount_apply_adds_fstab() {
    let mut r = make_mount_resource();
    r.path = Some("/mnt/shared".to_string());
    r.source = Some("nas:/vol1".to_string());
    r.fs_type = Some("nfs4".to_string());
    r.options = Some("rw,noatime".to_string());
    let script = apply_script(&r);
    assert!(
        script.contains("/etc/fstab"),
        "apply must reference /etc/fstab"
    );
    assert!(
        script.contains("nas:/vol1 /mnt/shared nfs4 rw,noatime 0 0"),
        "apply must add correctly formatted fstab entry"
    );
    assert!(
        script.contains("/etc/fstab") && (script.contains("grep -qxF") || script.contains("awk")),
        "apply must converge fstab on the declared line, not append when the \
         path is merely absent"
    );
}

#[test]
fn test_fj036_mount_state_query_contains_mountpoint() {
    let mut r = make_mount_resource();
    r.path = Some("/srv/nfs-data".to_string());
    let script = state_query_script(&r);
    assert!(
        script.contains("mountpoint -q '/srv/nfs-data'"),
        "state_query must check the mountpoint"
    );
    assert!(
        script.contains("findmnt -n -o SOURCE,FSTYPE,OPTIONS '/srv/nfs-data'"),
        "state_query must query mount details for the mountpoint"
    );
}

// -- Coverage boost tests --

#[test]
fn test_mount_check_mounted() {
    let mut r = make_mount_resource();
    r.path = Some("/mnt/backup-vol".to_string());
    let script = check_script(&r);
    assert!(
        script.contains("'/mnt/backup-vol'") && script.contains("findmnt"),
        "check must compare the MOUNTED source against the declared one: {script}"
    );
    assert!(
        script.contains("mounted:/mnt/backup-vol"),
        "check must emit mounted token: {script}"
    );
    assert!(
        script.contains("unmounted:/mnt/backup-vol"),
        "check must emit unmounted token: {script}"
    );
}

#[test]
fn test_mount_absent_cleanup() {
    let mut r = make_mount_resource();
    r.path = Some("/mnt/old-share".to_string());
    r.state = Some("absent".to_string());
    let script = apply_script(&r);
    assert!(
        script.contains("set -euo pipefail"),
        "absent script must have safety flags: {script}"
    );
    assert!(
        script.contains("umount '/mnt/old-share'"),
        "absent must generate umount: {script}"
    );
    assert!(
        script.contains("awk"),
        "absent must use awk on the exact mount point to remove fstab entry: {script}"
    );
    assert!(
        script.contains("/mnt/old-share"),
        "awk filter must reference the mount path: {script}"
    );
    assert!(
        script.contains("fstab"),
        "absent must reference /etc/fstab: {script}"
    );
    assert!(
        !script.contains("mount -t"),
        "absent must not mount anything: {script}"
    );
    assert!(
        !script.contains("mkdir"),
        "absent must not create directories: {script}"
    );
}

#[test]
fn test_fj153_mount_default_state_is_mounted() {
    let mut r = make_mount_resource();
    r.state = None;
    let script = apply_script(&r);
    assert!(script.contains("mount -t"), "default state should mount");
    assert!(
        script.contains("mkdir -p"),
        "default state should create dir"
    );
    assert!(
        script.contains("/etc/fstab"),
        "default state should update fstab"
    );
}

#[test]
fn test_fj153_unmounted_no_fstab_no_mkdir() {
    let mut r = make_mount_resource();
    r.state = Some("unmounted".to_string());
    let script = apply_script(&r);
    assert!(script.contains("umount"));
    assert!(!script.contains("mkdir"), "unmounted must not create dirs");
    assert!(!script.contains("sed"), "unmounted must not modify fstab");
    assert!(!script.contains("grep"), "unmounted must not check fstab");
}

#[test]
fn test_fj153_mount_tmpfs() {
    let mut r = make_mount_resource();
    r.source = Some("tmpfs".to_string());
    r.path = Some("/tmp/ramdisk".to_string());
    r.fs_type = Some("tmpfs".to_string());
    r.options = Some("size=512m,mode=1777".to_string());
    let script = apply_script(&r);
    assert!(script.contains("mount -t 'tmpfs' -o 'size=512m,mode=1777' 'tmpfs' '/tmp/ramdisk'"));
}

#[test]
fn test_fj153_absent_no_source_defaults() {
    let mut r = make_mount_resource();
    r.state = Some("absent".to_string());
    r.source = None;
    let script = apply_script(&r);
    assert!(script.contains("umount"));
    assert!(script.contains("awk"));
    assert!(!script.contains("mount -t"));
}

#[test]
fn test_mount_bind_type() {
    let mut r = make_mount_resource();
    r.path = Some("/srv/container-data".to_string());
    r.source = Some("/data/volumes/app1".to_string());
    r.fs_type = Some("none".to_string());
    r.options = Some("rbind".to_string());
    r.state = None;
    let script = apply_script(&r);
    assert!(
        script.contains("mount -t 'none' -o 'rbind' '/data/volumes/app1' '/srv/container-data'"),
        "bind mount must use correct fstype, options, source, and target: {script}"
    );
    assert!(
        script.contains("mkdir -p '/srv/container-data'"),
        "bind mount must create target directory: {script}"
    );
    assert!(
        script.contains("/data/volumes/app1 /srv/container-data none rbind 0 0"),
        "fstab entry must have correct format for bind mount: {script}"
    );
}

/// #1424: `state: unmounted` is converged when nothing is mounted at the target.
#[test]
fn mount_check_unmounted_is_converged_when_not_mounted() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    for name in ["findmnt", "mountpoint"] {
        let p = dir.path().join(name);
        std::fs::write(&p, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut r = make_mount_resource();
    r.state = Some("unmounted".to_string());
    r.path = Some("/mnt/forjar-1424".to_string());
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let status = std::process::Command::new("sh")
        .arg("-c")
        .arg(check_script(&r))
        .env("PATH", path)
        .status()
        .unwrap();
    assert!(status.success(), "unmounted target must pass check");
}

/// #1423: `absent` removed every fstab line containing the target, so removing
/// `/mnt/x` also deleted `/mnt/x2` and `/mnt/x/sub`. Runs the generated script
/// against a temp fstab (the literal `/etc/fstab` is swapped for it).
#[test]
fn mount_absent_keeps_sibling_fstab_lines() {
    let mut r = make_mount_resource();
    r.path = Some("/mnt/fj1423-data".to_string());
    r.state = Some("absent".to_string());
    let script = apply_script(&r).replace("/etc/fstab", "FSTAB_UNDER_TEST");
    let dir = std::env::temp_dir().join(format!("forjar-fstab-1423-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let fstab = dir.join("fstab");
    std::fs::write(
        &fstab,
        "/dev/sdb1 /mnt/fj1423-data ext4 defaults 0 0\n\
         /dev/sdc1 /mnt/fj1423-data2 ext4 defaults 0 0\n\
         /dev/sdd1 /mnt/fj1423-data/sub ext4 defaults 0 0\n",
    )
    .expect("write fstab");
    let script = script.replace("FSTAB_UNDER_TEST", &fstab.display().to_string());
    let out = std::process::Command::new("bash")
        .arg("-c")
        .arg(&script)
        .output()
        .expect("bash");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let left = std::fs::read_to_string(&fstab).expect("read fstab");
    assert!(
        !left.contains("/mnt/fj1423-data ext4"),
        "target line must go: {left}"
    );
    assert!(
        left.contains("/mnt/fj1423-data2 ext4"),
        "sibling must stay: {left}"
    );
    assert!(
        left.contains("/mnt/fj1423-data/sub ext4"),
        "child must stay: {left}"
    );
}

/// Review on #1523: a failing `awk` must not rewrite fstab. The old script
/// ran `awk ... || true; cat tmp > /etc/fstab`, so a failed awk truncated the
/// file to empty. Fails closed: the fstab is untouched and the apply errors.
#[test]
fn mount_absent_awk_failure_does_not_truncate_fstab() {
    let mut r = make_mount_resource();
    r.path = Some("/mnt/fj1523-data".to_string());
    r.state = Some("absent".to_string());
    let script = apply_script(&r).replace("/etc/fstab", "FSTAB_UNDER_TEST");
    let base = std::env::temp_dir().join(format!("forjar-fstab-1523-{}", std::process::id()));
    let bin = base.join("bin");
    std::fs::create_dir_all(&bin).expect("bin dir");
    let fake_awk = bin.join("awk");
    std::fs::write(&fake_awk, "#!/bin/sh\nexit 2\n").expect("write fake awk");
    std::process::Command::new("chmod")
        .arg("+x")
        .arg(&fake_awk)
        .status()
        .expect("chmod");
    let fstab = base.join("fstab");
    let original = "/dev/sdb1 /mnt/fj1523-data ext4 defaults 0 0\n\
                    /dev/sdc1 /mnt/fj1523-data2 ext4 defaults 0 0\n";
    std::fs::write(&fstab, original).expect("write fstab");
    let script = script.replace("FSTAB_UNDER_TEST", &fstab.display().to_string());
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = std::process::Command::new("bash")
        .arg("-c")
        .arg(&script)
        .env("PATH", path)
        .output()
        .expect("bash");
    assert!(
        !out.status.success(),
        "a failed awk must fail the apply, not pass silently"
    );
    let left = std::fs::read_to_string(&fstab).expect("read fstab");
    assert_eq!(left, original, "fstab must be untouched when awk fails");
}

/// #1539: run the `absent` check against a temp fstab (the literal `/etc/fstab`
/// is swapped for it), with `mountpoint` and `findmnt` stubbed to "not mounted".
/// Returns the marker the script printed: `absent:<t>` or `present:<t>`.
fn absent_check_marker(target: &str, fstab: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    for name in ["findmnt", "mountpoint"] {
        let p = dir.path().join(name);
        std::fs::write(&p, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let tab = dir.path().join("fstab");
    std::fs::write(&tab, fstab).unwrap();
    let mut r = make_mount_resource();
    r.state = Some("absent".to_string());
    r.path = Some(target.to_string());
    let script = check_script(&r).replace("/etc/fstab", &tab.display().to_string());
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(&script)
        .env("PATH", path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// #1539 a: not mounted and no fstab line is converged.
#[test]
fn mount_absent_check_converged_without_fstab_line() {
    let m = absent_check_marker("/mnt/fj1539a", "/dev/sdb1 /mnt/other ext4 defaults 0 0\n");
    assert_eq!(m, "absent:/mnt/fj1539a", "got {m}");
}

/// #1539 b: not mounted but an fstab line for the target is divergent.
#[test]
fn mount_absent_check_divergent_with_fstab_line() {
    let m = absent_check_marker("/mnt/fj1539b", "/dev/sdb1 /mnt/fj1539b ext4 defaults 0 0\n");
    assert_eq!(m, "present:/mnt/fj1539b", "got {m}");
}

/// #1539 c: a target with a space is written escaped (`\040`) in fstab; the
/// check must match that spelling, so the line is divergent.
#[test]
fn mount_absent_check_matches_escaped_space_target() {
    let m = absent_check_marker(
        "/mnt/my dir",
        "/dev/sdb1 /mnt/my\\040dir ext4 defaults 0 0\n",
    );
    assert_eq!(m, "present:/mnt/my dir", "got {m}");
}

/// #1539 d: a sibling line (`/mnt/x2` for target `/mnt/x`) is not a match.
#[test]
fn mount_absent_check_ignores_sibling_line() {
    let m = absent_check_marker(
        "/mnt/fj1539d",
        "/dev/sdc1 /mnt/fj1539d2 ext4 defaults 0 0\n",
    );
    assert_eq!(m, "absent:/mnt/fj1539d", "got {m}");
}

/// #1539 e: field 2 is compared as a string. `/mnt/07` is not `/mnt/7`, and
/// `/mnt/7` is a match.
#[test]
fn mount_absent_check_compares_numeric_looking_field_as_string() {
    let no = absent_check_marker("/mnt/7", "/dev/sdc1 /mnt/07 ext4 defaults 0 0\n");
    assert_eq!(no, "absent:/mnt/7", "got {no}");
    let yes = absent_check_marker("/mnt/7", "/dev/sdc1 /mnt/7 ext4 defaults 0 0\n");
    assert_eq!(yes, "present:/mnt/7", "got {yes}");
}
