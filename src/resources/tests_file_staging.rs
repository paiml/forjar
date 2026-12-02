//! forjar#638: the file arm stages to a per-run name, never a fixed one.

use super::file::*;
use super::tests_file::make_file_resource;

/// forjar#638: staged files carry a per-run suffix, so look for the prefix.
pub(super) fn has_staged_residue(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .contains(".forjar-new")
    })
}

/// forjar#638: the staging name is per-run and never the fixed `<path>.forjar-new`.
#[test]
fn test_638_staging_name_is_per_run() {
    let mut r = make_file_resource("/etc/conf", Some("x\n"));
    r.state = Some("file".to_string());
    let script = apply_script(&r);
    assert!(script.contains("mv -f '/etc/conf.forjar-new.'$$ '/etc/conf'"));
    assert_eq!(
        script.matches("forjar-new").count(),
        script.matches("forjar-new.'$$").count(),
        "every staging reference must carry the per-run suffix"
    );
}

/// forjar#634 review: an unreadable source fails before anything is staged.
#[test]
fn fj634_an_unreadable_source_leaves_no_staged_file() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("conf");
    std::fs::write(&target, "old\n").unwrap();
    let mut r = make_file_resource(target.to_str().unwrap(), None);
    r.source = Some(dir.path().join("no-such-source").display().to_string());
    r.owner = None;
    r.group = None;
    let applied = std::process::Command::new("bash")
        .arg("-c")
        .arg(apply_script(&r))
        .status()
        .unwrap();
    assert!(!applied.success());
    assert!(!has_staged_residue(dir.path()), "staged file left behind");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "old\n");
}

/// Lambda crisis-decider outage: `cp -p` copied the old file's 0555 onto the
/// staged copy, so the content write failed with EACCES before the declared
/// `chmod` ran. A declared mode gets the owner-write bit restored on the staged
/// copy; the declared `chmod` then sets the final mode.
#[test]
fn fj_outage_declared_mode_staged_copy_is_owner_writable() {
    let mut r = make_file_resource("/etc/conf", Some("x\n"));
    r.state = Some("file".to_string());
    r.mode = Some("0555".to_string());
    let script = apply_script(&r);
    assert!(
        script.contains(
            "cp -p '/etc/conf' '/etc/conf.forjar-new.'$$ && chmod u+w '/etc/conf.forjar-new.'$$"
        ),
        "declared-mode staged copy must be owner-writable:\n{script}"
    );
}

/// An undeclared mode keeps the old file's exact mode: no write bit is added.
#[test]
fn fj_outage_undeclared_mode_is_not_altered() {
    let mut r = make_file_resource("/etc/conf", Some("x\n"));
    r.state = Some("file".to_string());
    r.mode = None;
    let script = apply_script(&r);
    assert!(
        !script.contains("chmod u+w"),
        "undeclared mode must not gain a write bit:\n{script}"
    );
}
