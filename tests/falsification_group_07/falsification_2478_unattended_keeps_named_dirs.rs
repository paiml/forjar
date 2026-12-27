//! #2478: a run that nobody started by hand never removes a `budget_remove_dirs` clone.
//!
//! The real binary re-applies every resource because a file drifted. The budget names a clean,
//! pushed clone, which `forjar apply` would remove. A stub `mkdir` ends the budget's script
//! before it writes to a system folder; the removals come before that.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

fn sh(dir: &Path, script: &str) {
    let out = Command::new("sh")
        .args(["-euc", script])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

/// `(output, whether the clone is still there)` of `forjar <args>` after `drifted.txt` drifted.
fn run_after_drift(args: &[&str]) -> (String, bool) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    sh(
        &root,
        "git init -q --bare origin.git; git clone -q origin.git clone 2>/dev/null; cd clone; echo a > a
         git add a; git -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false commit -qm one
         git push -q origin HEAD",
    );
    let bin = root.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let real = ["/usr/bin/mkdir", "/bin/mkdir"]
        .into_iter()
        .find(|p| Path::new(p).exists())
        .unwrap();
    for (name, body) in [
        ("mkdir", format!("case \"$*\" in */usr/local/sbin*) echo stopped-by-stub >&2; exit 1;; esac\nexec {real} \"$@\"")),
        ("id", "echo 0".into()),
        ("runuser", "shift 3; exec \"$@\"".into()),
    ] {
        let p = bin.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let r = root.display();
    let config = format!(
        "version: \"1.0\"\nname: t\nmachines:\n  m1: {{ hostname: localhost, addr: 127.0.0.1 }}\nresources:\n  \
         f: {{ type: file, machine: m1, path: {r}/drifted.txt, content: good }}\n  \
         b:\n    type: disk_budget\n    machine: m1\n    path: {r}\n    budget_remove_dirs: [ {r}/clone ]\n    \
         budget_reclaim: [ {{ name: x, kind: cargo_target, roots: [ {r}/none ] }} ]\n"
    );
    std::fs::write(root.join("forjar.yaml"), config).unwrap();
    let forjar = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_forjar"))
            .args(args)
            .args(["-f", "forjar.yaml", "--state-dir", "state"])
            .current_dir(&root)
            .env(
                "PATH",
                format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()),
            )
            .output()
            .unwrap();
        String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned()
    };
    let first = forjar(&["apply", "--yes", "-r", "f"]);
    assert!(root.join("drifted.txt").exists(), "{first}");
    std::fs::write(root.join("drifted.txt"), "bad").unwrap();
    let text = forjar(args);
    (text, root.join("clone/a").exists())
}

#[test]
fn drift_auto_remediate_and_agent_auto_apply_keep_a_named_clone() {
    for args in [
        &["drift", "--auto-remediate"][..],
        &["agent", "--auto-apply"][..],
    ] {
        let (text, there) = run_after_drift(args);
        assert!(there, "{args:?} removed the clone: {text}");
        assert!(
            text.contains("nobody started this run by hand"),
            "{args:?}: {text}"
        );
    }
}

/// The control: the same machine, and a person who runs `apply`. Who cannot look at every process,
/// as an ordinary user cannot, gets a refusal for that reason and not for the other one.
#[test]
fn apply_removes_the_same_clone() {
    let (text, there) = run_after_drift(&["apply", "--yes", "--force"]);
    if std::fs::read_link("/proc/1/cwd").is_ok() {
        assert!(!there, "{text}");
    } else {
        assert!(
            there && text.contains("the look at /proc did not finish"),
            "{text}"
        );
    }
    assert!(!text.contains("nobody started this run"), "{text}");
}
