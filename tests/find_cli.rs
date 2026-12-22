//! Process-level tests for `forjar find`: the real binary, its exit codes and its streams.
#![cfg(unix)]

use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn find_in(dir: &Path, rest: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_forjar"))
        .arg("find")
        .args(rest)
        .arg("--root")
        .arg(dir)
        .output()
        .expect("run forjar find")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn touch(base: &Path, rel: &str, body: &[u8]) {
    let p = base.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, body).unwrap();
}

#[test]
fn find_prints_matches_and_prints_nothing_when_nothing_matches() {
    let dir = tempfile::tempdir().unwrap();
    touch(dir.path(), "notes.txt", b"hello");
    touch(dir.path(), "other.rs", b"fn x() {}");
    let hit = find_in(dir.path(), &["name:notes"]);
    assert!(hit.status.success(), "{}", stderr(&hit));
    let out = stdout(&hit);
    assert!(out.contains("notes.txt"), "{out}");
    assert!(!out.contains("other.rs"), "{out}");
    assert_eq!(out.lines().count(), 1, "{out}");
    let miss = find_in(dir.path(), &["name:absent"]);
    assert!(miss.status.success(), "{}", stderr(&miss));
    assert_eq!(stdout(&miss), "");
}

#[test]
fn find_refuses_a_term_it_does_not_know_and_prints_nothing() {
    let dir = tempfile::tempdir().unwrap();
    touch(dir.path(), "notes.txt", b"hello");
    // The bare word matches notes.txt, so a term that was silently dropped would print it.
    let o = find_in(dir.path(), &["notes", "size>1G"]);
    assert!(!o.status.success(), "size>1G must be refused");
    assert!(stderr(&o).contains("size>1G"), "{}", stderr(&o));
    assert_eq!(stdout(&o), "", "a refused query prints no match");
}

#[test]
fn find_refuses_an_empty_term_instead_of_widening_the_search() {
    let dir = tempfile::tempdir().unwrap();
    touch(dir.path(), "notes.txt", b"hello");
    for empty in ["", " \t"] {
        let o = find_in(dir.path(), &[empty, "notes"]);
        assert!(!o.status.success(), "{empty:?} must be refused");
        assert!(stderr(&o).contains("a term is empty"), "{}", stderr(&o));
        assert_eq!(stdout(&o), "");
    }
}

#[test]
fn find_never_prints_a_secret_file_and_refuses_a_secret_root() {
    let dir = tempfile::tempdir().unwrap();
    touch(dir.path(), "notes.txt", b"hello");
    touch(dir.path(), ".ssh/id_rsa", b"secret");
    touch(dir.path(), "tls.pem", b"secret");
    let files = find_in(dir.path(), &["kind:file"]);
    assert!(files.status.success(), "{}", stderr(&files));
    let out = stdout(&files);
    assert!(out.contains("notes.txt"), "{out}");
    assert!(!out.contains("id_rsa") && !out.contains("tls.pem"), "{out}");
    let named = find_in(dir.path(), &["name:id_rsa"]);
    assert!(named.status.success(), "{}", stderr(&named));
    assert_eq!(stdout(&named), "");

    // The root's own name contains "credential"; its child name is ordinary.
    let secret_root = dir.path().join("api_credentials");
    touch(&secret_root, "notes.txt", b"ordinary child");
    let refused = find_in(&secret_root, &["kind:file"]);
    assert!(!refused.status.success(), "a secret root must be refused");
    assert!(
        stderr(&refused).contains("excluded"),
        "{}",
        stderr(&refused)
    );
    assert_eq!(stdout(&refused), "");
}

#[test]
fn find_json_rows_carry_path_kind_mtime_and_uid() {
    let dir = tempfile::tempdir().unwrap();
    touch(dir.path(), "notes.txt", b"hello");
    let o = find_in(dir.path(), &["name:notes", "--json"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let out = stdout(&o);
    assert_eq!(out.lines().count(), 1, "{out}");
    let row: serde_json::Value =
        serde_json::from_str(out.trim()).expect("one JSON object per line");
    assert!(
        row["path"].as_str().unwrap().ends_with("notes.txt"),
        "{row}"
    );
    assert_eq!(row["kind"], "file", "{row}");
    assert!(row["mtime"].as_i64().is_some_and(|t| t > 0), "{row}");
    assert!(row["uid"].as_u64().is_some(), "{row}");
}

#[test]
fn find_ends_quietly_when_the_reader_closes_the_pipe() {
    let dir = tempfile::tempdir().unwrap();
    // Enough matches to overflow a pipe buffer, so the scan is still writing when the reader leaves.
    for i in 0..1500 {
        touch(dir.path(), &format!("bp_{i:05}_{}", "x".repeat(100)), b"x");
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_forjar"))
        .arg("find")
        .arg("name:bp_")
        .arg("--root")
        .arg(dir.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn forjar find");
    let mut out = child.stdout.take().expect("piped stdout");
    let mut head = [0u8; 64];
    let n = out.read(&mut head).expect("read the first bytes");
    assert!(n > 0, "the scan wrote output before the reader left");
    drop(out);
    let o = child.wait_with_output().expect("wait for forjar find");
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(!stderr(&o).contains("write stdout"), "{}", stderr(&o));
}
