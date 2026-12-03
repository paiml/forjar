//! The real tree (or the directory in PR_ROUTING_DIR) must be green.
use crate::check::*;
use std::path::PathBuf;

#[test]
fn workflows_dir_is_green() {
    let dir = match std::env::var("PR_ROUTING_DIR") {
        Ok(d) => PathBuf::from(d),
        Err(_) => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".github/workflows"),
    };
    let findings = check_dir(&dir);
    assert!(
        findings.is_empty(),
        "PR runner routing is red in {}:\n{}",
        dir.display(),
        render(&findings)
    );
}
