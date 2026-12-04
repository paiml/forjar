//! Direct tests for `watches_package_root`: a `rerun-if-changed` path that is the
//! package root or one of its ancestors makes cargo scan the whole checkout.

// This crate tests only `watches_package_root`; the module's other items
// (`stage`) are used by the build script and by falsification_build_rerun_root.rs.
#[allow(dead_code)]
#[path = "../build_binding.rs"]
mod build_binding;

use std::path::PathBuf;

fn fresh(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fj-watch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("pkg/src")).unwrap();
    d.join("pkg")
}

#[test]
fn the_root_itself_is_watched() {
    let root = fresh("self");
    assert!(build_binding::watches_package_root(".", &root));
}

#[test]
fn an_ancestor_of_the_root_is_watched() {
    let root = fresh("ancestor");
    assert!(build_binding::watches_package_root("..", &root));
}

#[test]
fn a_subdirectory_is_not_the_root() {
    let root = fresh("sub");
    assert!(!build_binding::watches_package_root("src", &root));
}

#[test]
fn a_missing_path_is_not_watched() {
    let root = fresh("missing");
    assert!(!build_binding::watches_package_root("no/such/path", &root));
}
