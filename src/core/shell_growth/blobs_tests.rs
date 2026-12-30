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

#[test]
fn close_shuts_down_reader_cleanly() {
    let dir = tempfile::tempdir().expect("temp folder");
    let git = |args: &[&str]| git_in(dir.path()).args(args).output().expect("git runs");
    assert!(git(&["init", "-q"]).status.success());
    std::fs::write(dir.path().join("f"), "#!/bin/sh\necho ok\n").expect("write");
    let out = git(&["hash-object", "-w", "--no-filters", "f"]);
    let oid = String::from_utf8_lossy(&out.stdout).trim().to_string();

    let mut blobs = Blobs::open(dir.path()).expect("reader");
    let blob: crate::core::shell_growth::Blob = blobs.get(&oid).expect("blob");
    assert_eq!(
        blob,
        Blob {
            shebang: true,
            lines: 2,
        }
    );
    blobs.close().expect("clean shutdown");
}

#[test]
fn non_blob_objects_error_without_desyncing_reader() {
    let dir = tempfile::tempdir().expect("temp folder");
    let git = |args: &[&str]| git_in(dir.path()).args(args).output().expect("git runs");
    assert!(git(&["init", "-q"]).status.success());
    std::fs::write(dir.path().join("script.sh"), "#!/bin/sh\necho hi\n").expect("write");
    assert!(git(&["add", "script.sh"]).status.success());
    // Large commit message (> 64 KiB pipe buffer) proves draining prevents pipe deadlock.
    let msg_path = dir.path().join("commit-msg.txt");
    std::fs::write(&msg_path, "x".repeat(128 * 1024)).expect("write commit msg");
    let msg_arg = msg_path.to_str().expect("utf-8 temp path");
    assert!(git(&[
        "-c",
        "user.name=test",
        "-c",
        "user.email=test@example.com",
        "commit",
        "-q",
        "-F",
        msg_arg,
    ])
    .status
    .success());
    let rev = |spec: &str| {
        let out = git(&["rev-parse", spec]);
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let commit_oid = rev("HEAD");
    let tree_oid = rev("HEAD^{tree}");
    let blob_oid = rev("HEAD:script.sh");

    let mut blobs = Blobs::open(dir.path()).expect("reader");
    let commit_err = blobs.get(&commit_oid).expect_err("commit is not a blob");
    assert!(commit_err.message().contains("commit"), "{commit_err}");
    let tree_err = blobs.get(&tree_oid).expect_err("tree is not a blob");
    assert!(tree_err.message().contains("tree"), "{tree_err}");
    assert_eq!(
        blobs.get(&blob_oid).expect("blob after non-blobs"),
        Blob {
            shebang: true,
            lines: 2,
        }
    );
    blobs
        .close()
        .expect("clean shutdown after non-blob lookups");
}

#[test]
fn rejects_empty_and_invalid_oids() {
    let dir = tempfile::tempdir().expect("temp folder");
    let git = |args: &[&str]| git_in(dir.path()).args(args).output().expect("git runs");
    assert!(git(&["init", "-q"]).status.success());
    let mut blobs = Blobs::open(dir.path()).expect("reader");
    for bad in [
        String::new(),
        "a".repeat(39),
        "a".repeat(41),
        "a".repeat(63),
        "a".repeat(65),
        "A".repeat(40),
        "g".repeat(40),
    ] {
        let err = blobs.get(&bad).expect_err("invalid oid");
        assert!(
            err.message().contains("not an object id"),
            "oid={bad:?} err={err}"
        );
    }
    blobs.close().expect("clean shutdown");
}

#[test]
fn drain_exact_retries_interrupted_fill_buf() {
    struct EintrReader<'a> {
        data: &'a [u8],
        pos: usize,
        interrupt_next: bool,
    }
    impl Read for EintrReader<'_> {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            unreachable!("drain_exact uses BufRead::fill_buf")
        }
    }
    impl BufRead for EintrReader<'_> {
        fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
            if self.interrupt_next {
                self.interrupt_next = false;
                return Err(Error::from(ErrorKind::Interrupted));
            }
            let end = (self.pos + 3).min(self.data.len());
            self.interrupt_next = end < self.data.len();
            Ok(&self.data[self.pos..end])
        }
        fn consume(&mut self, amt: usize) {
            self.pos += amt;
        }
    }

    let mut reader = EintrReader {
        data: b"hello\nworld\n",
        pos: 0,
        interrupt_next: true,
    };
    let mut collected = Vec::new();
    drain_exact(&mut reader, 12, |chunk| collected.extend_from_slice(chunk)).expect("retry EINTR");
    assert_eq!(collected, b"hello\nworld\n");
}

#[test]
fn parse_header_rejects_missing_newline_and_oid_mismatch() {
    let oid = "a".repeat(40);
    let other = "b".repeat(40);

    assert_eq!(
        parse_header(&format!("{oid} blob 42\n"), &oid),
        Header::Blob(42)
    );
    assert_eq!(
        parse_header(&format!("{oid} commit 100\n"), &oid),
        Header::Other("commit", 100)
    );
    assert_eq!(
        parse_header(&format!("{oid} missing\n"), &oid),
        Header::Missing
    );

    // Truncated header without trailing newline must be rejected.
    assert_eq!(
        parse_header(&format!("{oid} blob 42"), &oid),
        Header::Malformed
    );
    assert_eq!(
        parse_header(&format!("{oid} missing"), &oid),
        Header::Malformed
    );

    // Echoed OID mismatch must be rejected.
    assert_eq!(
        parse_header(&format!("{other} blob 42\n"), &oid),
        Header::Malformed
    );
    assert_eq!(
        parse_header(&format!("{other} missing\n"), &oid),
        Header::Malformed
    );
}
