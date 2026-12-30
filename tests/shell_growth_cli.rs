//! `forjar shell-growth` as a shipped binary: `contracts/shell-growth-v1.yaml`.

mod shell_growth_repo;

use shell_growth_repo::Repo;

#[test]
fn shrinking_and_deleting_pass() {
    let repo = Repo::new(&[("a.sh", "1\n2\n3\n"), ("b.bash", "1\n")]);
    repo.write(&[("a.sh", "1\n")]);
    std::fs::remove_file(repo.dir.path().join("b.bash")).expect("delete");
    repo.commit();
    let (code, out) = repo.judged();
    assert_eq!(code, 0, "{out}");
    assert_eq!(
        out,
        "shell-growth pass: 4 bash lines in 2 files at the merge base, 1 in 1 at head\n"
    );
}

#[test]
fn growth_and_a_new_file_are_each_said() {
    let repo = Repo::new(&[("a.sh", "1\n")]);
    repo.write(&[("a.sh", "1\n2"), ("n.sh", "")]);
    repo.commit();
    let (code, out) = repo.judged();
    assert_eq!(code, 1, "{out}");
    assert_eq!(
        out,
        "refused: \"n.sh\" is a new bash file (0 lines)\n\
         refused: bash lines grew by 1\n\
         shell-growth refused: 1 bash lines in 1 files at the merge base, 2 in 2 at head\n"
    );
}

#[test]
fn json_gives_the_same_facts() {
    let repo = Repo::new(&[("a.sh", "1\n")]);
    repo.write(&[("n.sh", "1\n")]);
    repo.commit();
    let out = repo.run(&["--base", "base", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("json");
    assert_eq!(v["verdict"], "refused");
    assert_eq!(v["grown_lines"], 1);
    assert_eq!(v["base"]["files"], 1);
    assert_eq!(v["at_head"]["lines"], 2);
    assert_eq!(v["refused"][0]["path"], "n.sh");
    assert!(v["refused"][0]["renamed_from"].is_null());
}

#[test]
fn what_cannot_be_measured_exits_2_and_prints_no_verdict() {
    let repo = Repo::new(&[("a.sh", "1\n")]);
    repo.git(&["checkout", "-q", "--orphan", "other"]);
    repo.write(&[("other", "")]);
    repo.commit();
    for args in [
        &["--base", "base"][..],
        &["--base", "no-such-ref"],
        &["--base=--all"],
        &["--base", "base", "--head", "no-such-ref"],
    ] {
        let out = repo.run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("not measured"));
    }
    std::fs::remove_dir_all(repo.dir.path().join(".git")).expect("unmake");
    assert_eq!(repo.judged().0, 2, "not a repository");
}

#[test]
fn git_missing_exits_2() {
    let repo = Repo::new(&[]);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_forjar"))
        .args(["shell-growth", "--base", "base", "--repo"])
        .arg(repo.dir.path())
        .env("PATH", "")
        .output()
        .expect("forjar runs");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("git could not be run"));
}

#[test]
fn growth_alone_is_refused() {
    let repo = Repo::new(&[("a.sh", "1\n")]);
    repo.write(&[("a.sh", "1\n2\n")]);
    repo.commit();
    let (code, out) = repo.judged();
    assert_eq!(code, 1, "{out}");
    assert!(out.starts_with("refused: bash lines grew by 1\n"), "{out}");
}

#[test]
fn a_shallow_clone_exits_2() {
    let origin = Repo::new(&[("a.sh", "1\n")]);
    origin.write(&[("b.sh", "2\n")]);
    origin.commit();
    assert_eq!(origin.judged().0, 1, "all commits");
    let url = format!("file://{}", origin.dir.path().display());
    let cut = Repo {
        dir: tempfile::tempdir().expect("temp folder"),
    };
    cut.git(&["clone", "-q", "--depth=1", &url, "."]);
    let out = cut.run(&["--base", "HEAD"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("shallow"));
}
