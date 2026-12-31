//! Which files `forjar shell-growth` counts: `contracts/shell-growth-v1.yaml`.

mod shell_growth_repo;

use shell_growth_repo::Repo;

const ODD: [&str; 4] = ["a b.sh", "q\"'.sh", "t\tb.sh", "n\nl.sh"];

#[test]
fn odd_names_move_without_a_refusal_and_print_on_one_line() {
    let repo = Repo::new(&ODD.map(|n| (n, n)));
    for name in &ODD {
        repo.git(&["mv", name, &format!("moved {name}")]);
    }
    repo.commit();
    let (code, out) = repo.judged();
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("5 bash lines in 4 files at the merge base, 5 in 4 at head"),
        "{out}"
    );
    repo.write(&[("new\nfile.sh", "")]);
    repo.commit();
    let (code, out) = repo.judged();
    assert_eq!((code, out.lines().count()), (1, 2), "{out}");
    assert!(out.contains(r#""new\nfile.sh""#), "{out}");
    assert!(
        out.contains("5 bash lines in 4 files at the merge base, 5 in 5 at head"),
        "{out}"
    );
}

#[test]
fn a_renamed_file_that_grew_is_refused() {
    let body = "one\ntwo\nthree\nfour\n";
    let repo = Repo::new(&[("a.sh", body), ("b.sh", "x\ny\n")]);
    repo.git(&["mv", "a.sh", "c.sh"]);
    repo.write(&[("c.sh", &format!("{body}five\n")), ("b.sh", "")]);
    repo.commit();
    let (code, out) = repo.judged();
    assert_eq!(code, 1, "{out}");
    assert!(
        out.starts_with("refused: \"c.sh\" was renamed from \"a.sh\" and grew from 4 to 5 lines\n"),
        "{out}"
    );
}

#[test]
fn python_that_becomes_bash_is_a_new_bash_file() {
    let repo = Repo::new(&[("a.py", "x\n"), ("run", "#!/usr/bin/env python3\n")]);
    repo.git(&["mv", "a.py", "a.sh"]);
    repo.write(&[("run", "#!/bin/sh\n")]);
    repo.commit();
    let (code, out) = repo.judged();
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("\"a.sh\" is a new bash file"), "{out}");
    assert!(out.contains("\"run\" is a new bash file"), "{out}");
}

#[cfg(unix)]
#[test]
fn shebang_files_and_shell_links_count_and_submodules_do_not() {
    let repo = Repo::new(&[("a.sh", "1\n")]);
    repo.write(&[("Makefile", "all:\n"), ("x.txt", "#!/bin/zsh\n")]);
    std::os::unix::fs::symlink("a.sh", repo.dir.path().join("link")).expect("symlink");
    repo.git(&["add", "-A"]);
    let link = "160000,1111111111111111111111111111111111111111,sub.sh";
    repo.git(&["update-index", "--add", "--cacheinfo", link]);
    repo.git(&["commit", "-q", "-m", "c"]);
    assert_eq!(repo.judged().0, 0);
    repo.write(&[("tool", "#!/usr/bin/env bash\r\n")]);
    repo.git(&["add", "tool"]);
    repo.git(&["commit", "-q", "-m", "c"]);
    let (code, out) = repo.judged();
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("2 in 2 at head"), "{out}");
    std::os::unix::fs::symlink("a.sh", repo.dir.path().join("link.sh")).expect("symlink");
    repo.commit();
    let (code, out) = repo.judged();
    assert_eq!(code, 1, "{out}");
    let link = "refused: \"link.sh// (symlink)\" is a new bash file (0 lines)";
    assert!(out.contains(link), "{out}");
}

#[test]
fn crlf_binary_and_a_last_line_without_a_newline_are_counted() {
    let repo = Repo::new(&[("a.sh", "1\r\n2\r\n"), ("b.sh", "\0\u{1}\n\0")]);
    repo.write(&[("a.sh", "1\r\n2")]);
    repo.commit();
    let (code, out) = repo.judged();
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("4 bash lines in 2 files at the merge base, 4 in 2"),
        "{out}"
    );
}

#[test]
fn only_git_objects_and_the_merge_base_are_read() {
    let repo = Repo::new(&[("a.sh", "1\n2\n")]);
    repo.git(&["checkout", "-q", "-b", "work"]);
    repo.commit();
    repo.git(&["checkout", "-q", "base", "-B", "main"]);
    repo.write(&[("a.sh", "")]);
    repo.commit();
    repo.git(&["checkout", "-q", "work"]);
    repo.write(&[("a.sh", "1\n2\n3\n"), ("untracked.sh", "1\n")]);
    let out = repo.run(&["--base", "main", "--head", "work"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("2 in 1 at head"));
}
