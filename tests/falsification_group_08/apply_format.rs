//! `apply --dry-run --format …` prints what the older flag printed, and never applies (#1557).

use std::path::Path;
use std::process::{Command, Stdio};

/// `(exit code, stdout, stderr)` of `forjar apply` with these flags.
fn apply(dir: &Path, flags: &str) -> (Option<i32>, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_forjar"));
    cmd.arg("apply").args(flags.split_whitespace());
    let out = cmd.current_dir(dir).stdin(Stdio::null()).output().unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    (out.status.code(), text(out.stdout), text(out.stderr))
}

fn fixture() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = (tmp.path().join("a.txt"), tmp.path().join("b.txt"));
    let config = format!(
        "version: \"1.0\"\nname: fx\nmachines:\n  local: {{hostname: localhost, addr: 127.0.0.1}}\n\
         resources:\n  a: {{type: file, machine: local, path: {}, content: x}}\n  \
         b: {{type: file, machine: local, path: {}, content: x, depends_on: [a]}}\n",
        a.display(),
        b.display()
    );
    std::fs::write(tmp.path().join("forjar.yaml"), config).unwrap();
    tmp
}

#[test]
fn each_format_is_its_older_spelling() {
    let fx = fixture();
    for (format, older) in [
        ("text", "--dry-run"),
        ("text", "--dry-run-diff"),
        ("text", "--dry-run-summary"),
        ("text", "--dry-run-shell"),
        ("json", "--dry-run-json"),
        ("graph", "--dry-run-graph"),
        ("graph", "--dry-run-verbose"),
        ("cost", "--dry-run-cost"),
        ("check", "--check"),
    ] {
        let new = apply(fx.path(), &format!("--dry-run --format {format}"));
        assert_eq!(new, apply(fx.path(), older), "{format} and {older}");
        assert!(!new.1.is_empty(), "{format} printed nothing");
        assert!(!fx.path().join("a.txt").exists(), "{format} applied");
    }
}

#[test]
fn output_is_events_or_refused_and_never_ignored() {
    for word in ["plan.json", "json", "text"] {
        let fx = fixture();
        let (code, _, err) = apply(fx.path(), &format!("--yes --output {word}"));
        assert_eq!(code, Some(1), "{word}: {err}");
        assert!(err.contains("--format"), "{word}: {err}");
        assert!(!fx.path().join("a.txt").exists(), "--output {word} applied");
    }
    for flags in ["--yes --output events", "--yes --format events"] {
        let fx = fixture();
        let (code, out, err) = apply(fx.path(), flags);
        assert_eq!(code, Some(0), "{flags}: {err}");
        let events = out.lines().filter(|l| l.starts_with('{'));
        let read = events.map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap());
        assert!(read.count() > 0, "{flags} printed no event: {out}");
        assert!(fx.path().join("a.txt").exists(), "{flags} applied nothing");
    }
}

#[test]
fn a_format_that_only_looks_is_refused_without_dry_run() {
    let fx = fixture();
    for flags in [
        "--format graph --yes",
        "--format cost --yes",
        "--format check --yes",
        "--dry-run-graph --format cost --yes",
        "--dry-run --format text --json",
        // From the review of #2506: the second older flag, and the ones that
        // print text, were not looked at.
        "--dry-run --dry-run-graph --dry-run-cost --format graph",
        "--dry-run --dry-run-graph --json --format graph",
        "--dry-run --dry-run-diff --format json",
        "--dry-run-summary --format graph",
        "--dry-run-shell --format cost --dry-run",
        "--output events --format json --yes",
        "--json --output events --format json --yes",
        "--dry-run --dry-run-graph --output events --format graph",
        "--dry-run --output events --format graph",
    ] {
        let (code, _, err) = apply(fx.path(), flags);
        assert_eq!(code, Some(1), "{flags}: {err}");
        assert!(err.contains("--format"), "{flags}: {err}");
        assert!(!fx.path().join("a.txt").exists(), "{flags} applied");
    }
    let (code, _, err) = apply(fx.path(), "--dry-run-diff --dry-run-shell --format text");
    assert_eq!(code, Some(0), "flags that agree: {err}");
    assert!(!fx.path().join("a.txt").exists(), "--dry-run-diff applied");
    // `json` is also the format of a real apply, as `--json` is.
    let (code, out, _) = apply(fx.path(), "--format json --yes");
    assert_eq!(code, Some(0));
    assert!(serde_json::from_str::<serde_json::Value>(&out).is_ok());
    assert!(fx.path().join("a.txt").exists());
}
