//! #1714: `git_out` returns `None` when git fails or prints nothing, so
//! `rerun_paths` outside a git tree stays empty instead of naming paths.

#[path = "../build_git.rs"]
mod build_git;

use std::path::PathBuf;

fn fresh(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fj1714-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn git_out_is_none_outside_a_git_tree() {
    let d = fresh("nogit");
    assert_eq!(build_git::git_out(&d, &["rev-parse", "HEAD"]), None);
}

#[test]
fn rerun_paths_is_empty_outside_a_git_tree() {
    let d = fresh("nogit-paths");
    assert!(build_git::rerun_paths(&d).is_empty());
}
