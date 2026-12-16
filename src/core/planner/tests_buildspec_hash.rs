//! FJ-CODEBUILD-001 row 7: the `cb_buildspec` file's CONTENT is part of the
//! desired state, and an unset `cb_buildspec` leaves every existing hash alone.
//!
//! Follows the GH-206 `source:` precedent in `tests_hash_source.rs`.

use super::hashing::hash_desired_state;
use crate::core::types::{MachineTarget, Resource, ResourceType};
use std::io::Write;

/// Desired-state hash of a fixed resource that does not set `cb_buildspec`,
/// pinned from the code before row 7 changed `hashing.rs`.
const PINNED_UNSET_HASH: &str =
    "blake3:2e4a14e314d8218fb7bb51fa9f7abdb67687684567a0cdb5de88b5a3c3322e8a";

/// A resource that predates row 7: it never mentions `cb_buildspec`.
fn pre_row7_resource() -> Resource {
    Resource {
        resource_type: ResourceType::File,
        machine: MachineTarget::Single("m1".to_string()),
        path: Some("/etc/app.conf".to_string()),
        content: Some("port=8080".to_string()),
        ..Default::default()
    }
}

fn write(path: &std::path::Path, body: &str) {
    let mut f = std::fs::File::create(path).expect("create");
    f.write_all(body.as_bytes()).expect("write");
    f.flush().expect("flush");
}

#[test]
fn unset_buildspec_leaves_the_pinned_hash() {
    assert_eq!(
        hash_desired_state(&pre_row7_resource()),
        PINNED_UNSET_HASH,
        "a resource that does not set cb_buildspec must keep its recorded hash"
    );
}

/// A `codebuild_project`-shaped resource whose buildspec is the file at `path`.
fn with_buildspec(path: &str) -> Resource {
    let mut r = pre_row7_resource();
    r.cloud.codebuild.cb_buildspec = Some(path.to_string());
    r
}

#[test]
fn buildspec_byte_change_changes_hash() {
    let dir = tempfile::tempdir().expect("tempdir");
    let spec = dir.path().join("buildspec.yml");
    let spec_str = spec.to_str().expect("utf8");

    write(&spec, "version: 0.2\nphases: {}\n");
    let h1 = hash_desired_state(&with_buildspec(spec_str));

    write(&spec, "version: 0.2\nphases: {build: {commands: [x]}}\n");
    let h2 = hash_desired_state(&with_buildspec(spec_str));

    assert_ne!(
        h1, h2,
        "editing the cb_buildspec file must change the desired-state hash, \
         or plan reports NoOp over a stale buildspec"
    );
}

#[test]
fn identical_buildspec_bytes_hash_identically() {
    let dir = tempfile::tempdir().expect("tempdir");
    let spec = dir.path().join("buildspec.yml");
    let spec_str = spec.to_str().expect("utf8");

    write(&spec, "version: 0.2\n");
    let h1 = hash_desired_state(&with_buildspec(spec_str));
    let h2 = hash_desired_state(&with_buildspec(spec_str));

    assert_eq!(h1, h2, "an unchanged buildspec must not force a re-apply");
}

#[test]
fn missing_buildspec_is_folded_and_differs_from_present() {
    let dir = tempfile::tempdir().expect("tempdir");
    let spec = dir.path().join("buildspec.yml");
    let spec_str = spec.to_str().expect("utf8");

    let h_missing = hash_desired_state(&with_buildspec(spec_str));
    assert_eq!(
        h_missing,
        hash_desired_state(&with_buildspec(spec_str)),
        "an unreadable buildspec hashes deterministically"
    );
    assert_ne!(
        h_missing,
        hash_desired_state(&pre_row7_resource()),
        "a set but unreadable cb_buildspec must not hash as if it were unset"
    );

    write(&spec, "version: 0.2\n");
    assert_ne!(
        h_missing,
        hash_desired_state(&with_buildspec(spec_str)),
        "a buildspec file appearing must change the hash"
    );
}

/// The real parse path: a YAML resource with `cb_buildspec` is parsed into the
/// field, and the planned hash of that parsed resource moves with the file.
#[test]
fn yaml_parsed_cb_buildspec_hash_moves_with_the_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let spec = dir.path().join("buildspec.yml");
    let spec_str = spec.to_str().expect("utf8");
    let yaml = format!(
        "version: \"1.0\"\nname: test\nresources:\n  project:\n    type: file\n    \
         machine: local\n    path: /etc/app.conf\n    content: port=8080\n    \
         cb_buildspec: \"{spec_str}\"\n"
    );
    let parse = |y: &str| -> Resource {
        let cfg: crate::core::types::ForjarConfig =
            serde_yaml_ng::from_str(y).expect("yaml parses");
        cfg.resources.get("project").expect("resource").clone()
    };

    write(&spec, "version: 0.2\nphases: {}\n");
    let r1 = parse(&yaml);
    assert_eq!(r1.cloud.codebuild.cb_buildspec.as_deref(), Some(spec_str));
    let h1 = hash_desired_state(&r1);

    write(&spec, "version: 0.2\nphases: {build: {commands: [x]}}\n");
    let h2 = hash_desired_state(&parse(&yaml));

    assert_ne!(
        h1, h2,
        "a YAML-declared cb_buildspec whose file changed must change the planned hash"
    );
}
