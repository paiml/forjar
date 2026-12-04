//! #1699: `nearest_existing_dir` climbs at most `max_up` levels and returns the
//! first existing directory above the path, or `None` when none is in reach.

#[path = "../build_git.rs"]
mod build_git;

use std::path::PathBuf;

fn fresh(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fj1699-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn returns_the_first_existing_ancestor_within_the_bound() {
    let base = fresh("first");
    std::fs::create_dir_all(base.join("refs")).unwrap();
    // refs/heads is missing, refs exists: the climb finds refs on the second step.
    let path = base.join("refs/heads/main");
    let got = build_git::nearest_existing_dir(path.to_str().unwrap(), 2);
    assert_eq!(got, Some(base.join("refs").to_string_lossy().into_owned()));
}

#[test]
fn the_bound_stops_the_climb_before_an_existing_ancestor() {
    let base = fresh("bound");
    std::fs::create_dir_all(base.join("refs")).unwrap();
    // With max_up = 1 only refs/heads is checked, and it is missing.
    let path = base.join("refs/heads/main");
    assert_eq!(
        build_git::nearest_existing_dir(path.to_str().unwrap(), 1),
        None
    );
}

#[test]
fn zero_bound_never_climbs() {
    let base = fresh("zero");
    let path = base.join("refs/heads/main");
    assert_eq!(
        build_git::nearest_existing_dir(path.to_str().unwrap(), 0),
        None
    );
}

#[test]
fn a_directory_path_returns_its_own_parent_not_itself() {
    let base = fresh("parent");
    std::fs::create_dir_all(base.join("a/b")).unwrap();
    // The first step is the parent, so a directory that exists is still returned
    // as the parent of the given path, not the path itself.
    let path = base.join("a/b");
    let got = build_git::nearest_existing_dir(path.to_str().unwrap(), 1);
    assert_eq!(got, Some(base.join("a").to_string_lossy().into_owned()));
}
