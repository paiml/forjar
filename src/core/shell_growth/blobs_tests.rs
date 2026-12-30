//! Unit tests of the blob reader.

use super::*;
use crate::core::gitenv::git_in;

#[test]
fn two_blobs_come_from_one_reader_and_a_missing_one_is_an_error() {
    let dir = tempfile::tempdir().expect("temp folder");
    let git = |args: &[&str]| git_in(dir.path()).args(args).output().expect("git runs");
    assert!(git(&["init", "-q"]).status.success());
    let store = |name: &str, content: &str| {
        std::fs::write(dir.path().join(name), content).expect("write");
        let out = git(&["hash-object", "-w", "--no-filters", name]);
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let (a, b) = (store("a", "#!/bin/sh\nx"), store("b", ""));
    let mut blobs = Blobs::open(dir.path()).expect("reader");
    let script = Blob {
        shebang: true,
        lines: 2,
    };
    assert_eq!(blobs.get(&a).expect("a"), script);
    assert_eq!(blobs.get(&b).expect("b").lines, 0);
    assert_eq!(blobs.get(&a).expect("a"), script);
    let missing = blobs.get(&"1".repeat(40)).expect_err("no such object");
    assert!(missing.message().contains("missing"), "{missing}");
}

#[test]
fn lines_are_counted_over_more_than_one_buffer() {
    let dir = tempfile::tempdir().expect("temp folder");
    let git = |args: &[&str]| git_in(dir.path()).args(args).output().expect("git runs");
    assert!(git(&["init", "-q"]).status.success());
    let mut blobs = Blobs::open(dir.path()).expect("reader");
    let long = [&b"#!/bin/sh\n"[..], &b"x\n".repeat(50_000), b"end"].concat();
    for (content, lines, shebang) in [
        (&b"a"[..], 1, false),
        (b"a\n", 1, false),
        (b"a\r\nb", 2, false),
        (b"\0\n\xff\n\0", 3, false),
        (&long, 50_002, true),
    ] {
        std::fs::write(dir.path().join("f"), content).expect("write");
        let out = git(&["hash-object", "-w", "--no-filters", "f"]);
        let oid = String::from_utf8_lossy(&out.stdout).trim().to_string();
        assert_eq!(blobs.get(&oid).expect("blob"), Blob { shebang, lines });
    }
    let two = blobs.get("a\nb").expect_err("two questions in one");
    assert!(two.message().contains("not an object id"), "{two}");
}
