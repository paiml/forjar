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
    let hit = find_in(dir.path(), &["notes"]);
    assert!(hit.status.success(), "{}", stderr(&hit));
    let out = stdout(&hit);
    assert!(out.contains("notes.txt"), "{out}");
    assert!(!out.contains("other.rs"), "{out}");
    assert_eq!(out.lines().count(), 1, "{out}");
    let miss = find_in(dir.path(), &["absent"]);
    assert!(miss.status.success(), "{}", stderr(&miss));
    assert_eq!(stdout(&miss), "");
}

#[test]
fn find_needs_every_word_and_ignores_letter_case() {
    let dir = tempfile::tempdir().unwrap();
    touch(dir.path(), "Report-March.txt", b"x");
    touch(dir.path(), "report-april.txt", b"x");
    for words in [&["REPORT", "march"][..], &["march report"][..]] {
        let o = find_in(dir.path(), words);
        assert!(o.status.success(), "{}", stderr(&o));
        let out = stdout(&o);
        assert!(out.contains("Report-March.txt"), "{words:?}: {out}");
        assert_eq!(out.lines().count(), 1, "{words:?}: {out}");
    }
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
fn find_refuses_an_empty_word_instead_of_widening_the_search() {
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
    let files = find_in(dir.path(), &["s"]);
    assert!(files.status.success(), "{}", stderr(&files));
    let out = stdout(&files);
    assert!(out.contains("notes.txt"), "{out}");
    assert!(!out.contains("id_rsa") && !out.contains("tls.pem"), "{out}");
    let named = find_in(dir.path(), &["id_rsa"]);
    assert!(named.status.success(), "{}", stderr(&named));
    assert_eq!(stdout(&named), "");

    // The root's own name contains "credential"; its child name is ordinary.
    let secret_root = dir.path().join("api_credentials");
    touch(&secret_root, "notes.txt", b"ordinary child");
    let refused = find_in(&secret_root, &["s"]);
    assert!(!refused.status.success(), "a secret root must be refused");
    assert!(
        stderr(&refused).contains("excluded"),
        "{}",
        stderr(&refused)
    );
    assert_eq!(stdout(&refused), "");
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
        .arg("bp_")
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

#[test]
fn find_by_kind_as_json_prints_one_object_per_match() {
    let dir = tempfile::tempdir().unwrap();
    touch(dir.path(), "notes/notes.txt", b"hello");
    let o = find_in(dir.path(), &["kind:file", "name:notes", "--json"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let out = stdout(&o);
    assert_eq!(out.lines().count(), 1, "{out}");
    let row: serde_json::Value = serde_json::from_str(out.trim()).expect("a JSON object");
    assert!(row["path"].as_str().unwrap().ends_with("notes/notes.txt"));
    assert_eq!(row["kind"], "file", "{row}");
    assert!(row["mtime"].as_i64().is_some_and(|t| t > 0), "{row}");
}

#[test]
fn find_exits_1_whatever_words_the_refused_input_holds() {
    let dir = tempfile::tempdir().unwrap();
    // Exit 4 tells a script to retry. Words in a path or a term must not choose the code.
    for word in ["connection", "SSH", "partial"] {
        let bad_root = find_in(&dir.path().join(word), &["notes"]);
        assert_eq!(
            bad_root.status.code(),
            Some(1),
            "root {word}: {}",
            stderr(&bad_root)
        );
        let bad_term = find_in(dir.path(), &[&format!("size>{word}")]);
        assert_eq!(
            bad_term.status.code(),
            Some(1),
            "term {word}: {}",
            stderr(&bad_term)
        );
    }
}

/// The command `forjar find-index --root ROOT --db DB`.
fn index(root: &Path, db: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_forjar"))
        .arg("find-index")
        .arg("--root")
        .arg(root)
        .arg("--db")
        .arg(db)
        .output()
        .expect("run forjar find-index")
}

#[test]
fn find_index_saves_the_list_and_keeps_every_kind_of_secret_out() {
    let dir = tempfile::tempdir().unwrap();
    let (root, db) = (dir.path().join("root"), dir.path().join("index.db"));
    touch(&root, "a/notes.txt", b"hello");
    let secrets = [
        ".ssh/zz01",
        ".gnupg/zz02",
        ".aws/zz03",
        ".kube/zz04",
        ".config/gh/zz05",
        ".docker/config.json",
        ".cargo/credentials.toml",
        ".claude/.credentials.json",
        ".claude/zz06-auth.json",
        ".mozilla/zz07",
        ".config/google-chrome/zz08",
        "a/.netrc",
        "a/.git-credentials",
        "a/zz09.pem",
        "a/zz10.key",
        "a/zz11.p12",
        "a/.env",
        "a/.env.local",
        "a/zz12-secret.txt",
        "a/zz13-credentials.json",
        "a/zz14_token",
        "a/id_rsa",
        "a/id_ed25519.pub",
    ];
    for secret in secrets {
        touch(&root, secret, b"x");
    }
    let o = index(&root, &db);
    assert!(o.status.success(), "{}", stderr(&o));
    let raw = fs::read(&db).unwrap();
    let holds = |text: &str| raw.windows(text.len()).any(|w| w == text.as_bytes());
    assert!(holds("a/notes.txt"));
    for secret in secrets {
        let name = secret.rsplit('/').next().unwrap();
        assert!(!holds(name), "{secret} is in the list");
    }
    // `a`, `a/notes.txt` and the plain parent folders `.config`, `.docker`, `.cargo`, `.claude`.
    assert_eq!(stdout(&o), "indexed 6 entries\n");
    touch(dir.path(), ".ssh/config", b"x");
    let o = index(&dir.path().join(".ssh"), &db);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("it is a secret path"), "{}", stderr(&o));
    assert_eq!(fs::read(&db).unwrap(), raw, "the old list stays");
}

#[test]
fn find_index_refuses_without_leaving_a_file_and_keeps_a_list_an_empty_scan_would_replace() {
    let dir = tempfile::tempdir().unwrap();
    let (root, db) = (dir.path().join("root"), dir.path().join("index.db"));
    touch(&root, "notes.txt", b"x");
    let other = dir.path().join("other.db");
    fs::write(&other, b"of another program").unwrap();
    fs::create_dir_all(dir.path().join("repo/.git")).unwrap();
    let slashed = format!("{}/", dir.path().join("repo").display());
    for refused in [other.as_path(), Path::new(&slashed)] {
        let o = index(&root, refused);
        assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    }
    assert!(!dir.path().join("other.db.lock").exists());
    assert!(!dir.path().join("repo/.lock").exists());

    assert!(index(&root, &db).status.success());
    let good = fs::read(&db).unwrap();
    // The disk is gone: its folder is there and empty.
    fs::remove_file(root.join("notes.txt")).unwrap();
    let o = index(&root, &db);
    assert_eq!(o.status.code(), Some(1), "{}", stdout(&o));
    assert!(stderr(&o).contains("holds nothing"), "{}", stderr(&o));
    assert_eq!(fs::read(&db).unwrap(), good);
}

#[test]
fn find_index_takes_a_name_like_a_uri_as_a_name_and_names_an_unreadable_list() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    touch(&root, "notes.txt", b"x");
    let o = Command::new(env!("CARGO_BIN_EXE_forjar"))
        .current_dir(dir.path())
        .args(["find-index", "--root", "root", "--db", "file:app.db"])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    let db = dir.path().join("file:app.db");
    assert!(fs::read(&db).unwrap().starts_with(b"SQLite format 3"));
    fs::set_permissions(&db, fs::Permissions::from_mode(0o000)).unwrap();
    // Root reads every file, and then there is nothing to tell.
    if fs::File::open(&db).is_ok() {
        return;
    }
    let o = index(&root, &db);
    assert!(stderr(&o).contains("Permission denied"), "{}", stderr(&o));
}

#[test]
fn find_from_a_list_answers_as_the_live_search_does_and_tells_its_age() {
    let dir = tempfile::tempdir().unwrap();
    let (root, db) = (dir.path().join("root"), dir.path().join("index.db"));
    for i in 0..300 {
        touch(&root, &format!("d{}/sub/notes-{i}.txt", i % 7), b"x");
    }
    touch(&root, "p/target/debug/notes.o", b"x");
    touch(&root, "p/Notes \u{202e}.md", b"x");
    let o = index(&root, &db);
    assert!(o.status.success(), "{}", stderr(&o));
    let list = db.to_str().unwrap();
    for query in [
        &["notes"][..],
        &["kind:dir"],
        &["kind:store", "name:target"],
        &["kind:file", "notes-1"],
        &["absent"],
    ] {
        for json in [&[][..], &["--json"]] {
            let live = find_in(&root, &[query, json].concat());
            let saved = find_in(&root, &[query, json, &["--db", list]].concat());
            assert!(saved.status.success(), "{}", stderr(&saved));
            let saved = stdout(&saved);
            let (head, rows) = saved.split_once('\n').expect("a first line");
            assert_eq!(rows, stdout(&live), "{query:?} {json:?}");
            assert!(query == ["absent"] || !rows.is_empty(), "{query:?}");
            match json.is_empty() {
                true => assert!(head.starts_with("# from a list ") && head.ends_with(" s old")),
                false => {
                    let head: serde_json::Value = serde_json::from_str(head).expect("JSON");
                    assert!(head["list_age_secs"].as_u64().is_some_and(|a| a < 600));
                }
            }
        }
    }
    // A path that is gone stays a row of the list: the reader has to look again.
    fs::remove_file(root.join("p/Notes \u{202e}.md")).unwrap();
    let saved = find_in(&root, &["md", "--db", list]);
    assert_eq!(stdout(&saved).lines().count(), 2, "{}", stdout(&saved));
}

#[test]
fn find_from_a_list_refuses_instead_of_answering_empty() {
    let dir = tempfile::tempdir().unwrap();
    let (root, db) = (dir.path().join("root"), dir.path().join("index.db"));
    touch(&root, "notes.txt", b"x");
    assert!(index(&root, &db).status.success());
    let list = db.to_str().unwrap();
    let fresh = find_in(&root, &["notes", "--db", list, "--max-age", "1h"]);
    assert!(fresh.status.success(), "{}", stderr(&fresh));
    std::thread::sleep(std::time::Duration::from_millis(2100));
    let old = find_in(&root, &["notes", "--db", list, "--max-age", "1s"]);
    let other = find_in(dir.path(), &["notes", "--db", list]);
    for (o, why) in [(old, "more than 1 s"), (other, "is not a list of")] {
        assert_eq!(o.status.code(), Some(5), "{}", stderr(&o));
        assert!(stderr(&o).contains(why), "{}", stderr(&o));
        assert_eq!(stdout(&o), "");
    }
    let missing = dir.path().join("none.db");
    for extra in [
        &["--db", missing.to_str().unwrap()][..],
        &["--db", list, "--max-age", "soon"],
    ] {
        let o = find_in(&root, &[&["notes"][..], extra].concat());
        assert_eq!(o.status.code(), Some(1), "{extra:?}: {}", stderr(&o));
        assert_eq!(stdout(&o), "");
    }
    let alone = find_in(&root, &["notes", "--max-age", "1h"]);
    assert!(!alone.status.success(), "--max-age needs --db");
    assert_eq!(stdout(&alone), "");
}

#[test]
fn every_line_of_a_json_answer_from_a_list_is_an_object_and_only_the_first_is_the_list() {
    let dir = tempfile::tempdir().unwrap();
    let (root, db) = (dir.path().join("root"), dir.path().join("index.db"));
    touch(&root, "a/notes.txt", b"x");
    touch(&root, "a/notes \u{202e}\n.md", b"x");
    assert!(index(&root, &db).status.success());
    for (query, rows) in [("notes", 2), ("absent", 0)] {
        let o = find_in(&root, &[query, "--json", "--db", db.to_str().unwrap()]);
        assert!(o.status.success(), "{}", stderr(&o));
        let lines: Vec<serde_json::Value> = stdout(&o)
            .lines()
            .map(|l| serde_json::from_str(l).expect("every line is JSON"))
            .collect();
        assert_eq!(lines.len(), rows + 1, "{lines:?}");
        assert_eq!(lines[0]["type"], "list", "{lines:?}");
        assert!(lines[0]["list_age_secs"].is_u64(), "{lines:?}");
        for row in &lines[1..] {
            assert!(row["path"].is_string() && row["type"].is_null(), "{row}");
        }
    }
}

#[test]
fn find_from_a_list_that_lost_rows_or_is_of_a_replaced_folder_prints_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (root, db) = (dir.path().join("root"), dir.path().join("index.db"));
    touch(&root, "notes.txt", b"x");
    let ask = |extra: &[&str]| {
        let list = ["notes", "--db", db.to_str().unwrap()];
        find_in(&root, &[&list[..], extra].concat())
    };
    let refused = |o: Output, code: i32, why: &str| {
        assert_eq!(o.status.code(), Some(code), "{why}: {}", stderr(&o));
        assert!(stderr(&o).contains(why), "{why}: {}", stderr(&o));
        assert_eq!(stdout(&o), "", "{why}");
    };
    assert!(index(&root, &db).status.success());
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute("DELETE FROM entry", []).unwrap();
    drop(conn);
    refused(ask(&[]), 1, "is damaged: it holds 0 of 1");

    assert!(index(&root, &db).status.success());
    // The same path and the same device number, another folder: as after a swap of disks.
    fs::rename(&root, dir.path().join("away")).unwrap();
    touch(&root, "other.txt", b"x");
    refused(ask(&[]), 5, "is not a list of");

    fs::set_permissions(&db, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&db).is_err() {
        refused(ask(&[]), 1, "Permission denied");
    }
}

#[test]
fn find_refuses_a_max_age_that_fits_no_number() {
    let dir = tempfile::tempdir().unwrap();
    let (root, db) = (dir.path().join("root"), dir.path().join("index.db"));
    touch(&root, "notes.txt", b"x");
    assert!(index(&root, &db).status.success());
    let days = "213503982334602d";
    let o = find_in(
        &root,
        &["notes", "--db", db.to_str().unwrap(), "--max-age", days],
    );
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert!(stderr(&o).contains("too large"), "{}", stderr(&o));
}

#[test]
fn a_list_of_a_tree_it_could_not_read_in_full_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let (root, db) = (dir.path().join("root"), dir.path().join("index.db"));
    touch(&root, "notes.txt", b"x");
    // Two chains of folders of 200 bytes, the second moved below the first: the full path then
    // passes 4096 bytes, which no single call could have made.
    let name = "n".repeat(200);
    let chain = |from: &Path| (0..13).fold(from.to_path_buf(), |p, _| p.join(&name));
    let side = root.with_file_name("side");
    std::fs::create_dir_all(chain(&root)).unwrap();
    std::fs::create_dir_all(chain(&side)).unwrap();
    std::fs::rename(side.join(&name), chain(&root).join("more")).unwrap();
    let o = index(&root, &db);
    assert!(o.status.success(), "{}", stderr(&o));
    let said = "incomplete: 1 paths could not be read";
    assert!(stdout(&o).contains(said), "{}", stdout(&o));
    let list = ["notes", "--db", db.to_str().unwrap()];
    let text = stdout(&find_in(&root, &list));
    let head = text.lines().next().unwrap();
    assert!(head.ends_with(&format!("s old, {said}")), "{head}");
    let json = stdout(&find_in(&root, &[&list[..], &["--json"]].concat()));
    let head: serde_json::Value = serde_json::from_str(json.lines().next().unwrap()).unwrap();
    assert_eq!(head["incomplete"], true, "{head}");
    assert_eq!(head["not_read"], 1, "{head}");
}
