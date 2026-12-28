//! PMAT-2526: a change that adds a function below grade A is refused by name.
//!
//! The script runs in a repository of its own with a stand-in for pmat, which
//! prints the `grades.json` of the tree it is asked about.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

const SCRIPT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/scripts/ratchets/new-below-a.sh"
);

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// `file name grade` words, as pmat's JSON. A function is as long as its grade says;
/// `f:X` is an `f` with the signature `f:X`.
fn grades(list: &[[&str; 3]]) -> String {
    let one = |[f, n, g]: &[&str; 3]| {
        format!(
            r#"{{"file_path":"{f}","function_name":"{}","signature":"{n}","tdg_grade":"{g}","loc":{}}}"#,
            n.split(':').next().unwrap_or(n),
            g.as_bytes()[0]
        )
    };
    format!("[{}]", list.iter().map(one).collect::<Vec<_>>().join(","))
}

/// The verdict for a repository whose grades go from `was` to `now`.
fn run(was: &str, now: &str, with_pmat: bool) -> (bool, String) {
    let dir = tempfile::tempdir().expect("a folder");
    let (repo, bin) = (dir.path().join("repo"), dir.path().join("bin"));
    fs::create_dir_all(&repo).expect("repo");
    fs::create_dir_all(&bin).expect("bin");
    git(&repo, &["init", "-q"]);
    for text in [was, now] {
        fs::write(repo.join("grades.json"), text).expect("grades");
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "x"]);
    }
    if with_pmat {
        let pmat = bin.join("pmat");
        fs::write(&pmat, "#!/bin/sh\ncat grades.json\n").expect("pmat");
        fs::set_permissions(&pmat, fs::Permissions::from_mode(0o755)).expect("mode");
    }
    let out: Output = Command::new("bash")
        .args([SCRIPT, "HEAD^1"])
        .current_dir(&repo)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .output()
        .expect("bash runs");
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.success(), said)
}

const OLD: [&str; 3] = ["a.rs", "old", "B"];

#[test]
fn a_new_function_below_a_is_refused_by_name() {
    let (ok, said) = run(
        &grades(&[OLD]),
        &grades(&[OLD, ["b.rs", "fresh", "A-"]]),
        true,
    );
    assert!(!ok && said.contains("b.rs\tfresh"), "{said}");
}

#[test]
fn one_repaired_and_one_added_is_refused() {
    let now = grades(&[["a.rs", "old", "A"], ["a.rs", "fresh", "B+"]]);
    let (ok, said) = run(&grades(&[OLD]), &now, true);
    assert!(!ok && said.contains("a.rs\tfresh"), "{said}");
}

/// The review of #2532 found this one: the same name is not the same function.
#[test]
fn a_repair_does_not_pay_for_another_function_of_that_name() {
    let was = grades(&[["a.rs", "new", "B"], ["b.rs", "x", "A"]]);
    let now = grades(&[["a.rs", "new", "A"], ["b.rs", "new", "C"]]);
    let (ok, said) = run(&was, &now, true);
    assert!(!ok && said.contains("b.rs\tnew"), "{said}");
}

/// Namesakes in one file: one repaired and one worse, one added above a repaired
/// one, and a copy of the one that stays.
#[test]
fn a_repair_does_not_pay_for_a_namesake() {
    let new = |file, grade| [file, "new", grade];
    let (a, b) = ("a.rs", "b.rs");
    for (was, now) in [
        (
            vec![new(a, "C"), new(a, "A")],
            vec![new(a, "A"), new(a, "D")],
        ),
        (vec![new(a, "C")], vec![new(a, "D"), new(a, "A")]),
        (
            vec![new(a, "C"), new(a, "D")],
            vec![new(a, "A"), new(a, "D"), new(b, "D")],
        ),
    ] {
        let (ok, said) = run(&grades(&was), &grades(&now), true);
        assert!(!ok && said.contains(" 1 new"), "{was:?} {now:?}: {said}");
    }
}

/// A function that was below A stays known when it changes among namesakes.
#[test]
fn a_change_below_a_is_not_new() {
    let was = grades(&[["a.rs", "fmt", "C"], ["a.rs", "fmt", "A"]]);
    let now = grades(&[["a.rs", "fmt", "B"], ["a.rs", "fmt", "A"]]);
    let (ok, said) = run(&was, &now, true);
    assert!(ok, "{said}");
}

/// The old `new` changed in place, and a copy of it as it was came to `b.rs`;
/// the second time a repair elsewhere hides it from the total.
#[test]
fn one_old_function_does_not_pay_for_two() {
    let new = |file, grade| [file, "new", grade];
    let mut was = vec![new("a.rs", "C")];
    let mut now = vec![new("a.rs", "D"), new("b.rs", "C")];
    for _ in 0..2 {
        let (ok, said) = run(&grades(&was), &grades(&now), true);
        assert!(!ok && said.contains("b.rs\tnew"), "{said}");
        was.push(["c.rs", "g", "C"]);
        now.push(["c.rs", "g", "A"]);
    }
}

/// Two of one name in one file, told apart by their signatures.
#[test]
fn a_signature_tells_namesakes_apart() {
    let was = grades(&[["a.rs", "f:X", "C"], ["a.rs", "f:Y", "A"]]);
    for now in [
        [["a.rs", "f:Y", "D"], ["a.rs", "f:X", "A"]],
        [["a.rs", "f:Z", "D"], ["a.rs", "f:Y", "A"]],
    ] {
        let (ok, said) = run(&was, &grades(&now), true);
        assert!(!ok && said.contains(" 1 new"), "{now:?}: {said}");
    }
}

/// The one that moved left a good one of its name behind.
#[test]
fn a_good_one_in_the_old_place_does_not_make_a_move_new() {
    let was = grades(&[["a.rs", "f", "C"]]);
    let now = grades(&[["a.rs", "f", "A"], ["b.rs", "f", "C"]]);
    let (ok, said) = run(&was, &now, true);
    assert!(ok, "{said}");
}

#[test]
fn a_function_that_got_worse_is_refused() {
    let (ok, said) = run(
        &grades(&[["a.rs", "f", "A+"]]),
        &grades(&[["a.rs", "f", "A-"]]),
        true,
    );
    assert!(!ok && said.contains("a.rs\tf"), "{said}");
}

#[test]
fn old_and_moved_functions_pass() {
    let was = grades(&[OLD, ["a.rs", "moved", "C"]]);
    let now = grades(&[OLD, ["b.rs", "moved", "C"], ["b.rs", "good", "A"]]);
    let (ok, said) = run(&was, &now, true);
    assert!(ok && said.contains("2 at the base, 2 now"), "{said}");
}

#[test]
fn what_can_not_be_measured_fails() {
    for (now, with_pmat) in [
        ("[]", true),
        ("no json", true),
        ("[{}]", true),
        ("[{}]", false),
    ] {
        let (ok, said) = run(&grades(&[OLD]), now, with_pmat);
        assert!(!ok && said.contains("UNMEASURED"), "{now}: {said}");
    }
}
