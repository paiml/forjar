//! Direct tests for `watches_package_root`: a `rerun-if-changed` path that is the
//! package root or one of its ancestors makes cargo scan the whole checkout.

// `stage` is used by the other target that includes this module
// (falsification_build_rerun_root); this binary only needs `watches_package_root`.
#[allow(dead_code)]
#[path = "../../build_binding.rs"]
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

#[test]
fn stage_copies_the_source_and_returns_the_staged_path() {
    let root = fresh("stage-copy");
    let src = root.join("src/binding.yaml");
    let bytes = b"kind: binding\nname: forjar\n";
    std::fs::write(&src, bytes).unwrap();
    let out_dir = root.join("out");
    let staged = build_binding::stage(&out_dir, &src).expect("stage succeeds");
    assert!(staged.ends_with("binding-stage/forjar/binding.yaml"));
    assert_eq!(std::fs::read(&staged).unwrap(), bytes);
}

#[test]
fn stage_gives_the_copy_the_source_mtime() {
    let root = fresh("stage-mtime");
    let src = root.join("src/binding.yaml");
    std::fs::write(&src, b"kind: binding\n").unwrap();
    let past = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&src)
        .unwrap()
        .set_modified(past)
        .unwrap();
    let out_dir = root.join("out");
    let staged = build_binding::stage(&out_dir, &src).expect("stage succeeds");
    assert_eq!(
        std::fs::metadata(&staged).unwrap().modified().unwrap(),
        std::fs::metadata(&src).unwrap().modified().unwrap()
    );
}
