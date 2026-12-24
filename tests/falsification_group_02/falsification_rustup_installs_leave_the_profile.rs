//! A rustup install in a workflow must pass `--no-modify-path`.
//!
//! Without it the installer edits the login profile of the account it runs
//! as, and on a machine that is kept between runs that edit stays. A job puts
//! cargo on its own `PATH` instead.

use serde_yaml_ng::Value;
use std::path::Path;

const FLAG: &str = "--no-modify-path";

/// The shell commands of a `run:` block: comments dropped, a command spread
/// over lines joined, `;`, `&&` and `||` split. A pipeline stays in one piece.
fn commands(run: &str) -> Vec<String> {
    let mut joined = String::new();
    for line in run.lines().map(str::trim) {
        let line = line.split(" #").next().unwrap_or_default().trim_end();
        if line.starts_with('#') {
            continue;
        }
        if let Some(head) = line.strip_suffix('\\') {
            joined.push_str(head);
            joined.push(' ');
            continue;
        }
        joined.push_str(line);
        let open = ["|", "&&"].iter().any(|op| line.ends_with(op));
        joined.push(if open { ' ' } else { ';' });
    }
    joined
        .replace("&&", ";")
        .replace("||", ";")
        .split(';')
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect()
}

fn words(segment: &str) -> impl Iterator<Item = &str> {
    segment
        .split_whitespace()
        .map(|w| w.trim_matches(|c| "\"'()".contains(c)))
}

/// The file name of the program a pipeline segment runs.
fn program(segment: &str) -> &str {
    let prefix = |w: &&str| {
        [
            "sudo", "env", "exec", "sh", "bash", "if", "then", "else", "!", "&",
        ]
        .contains(w)
            || w.starts_with('-')
            || w.contains('=')
    };
    let word = words(segment).find(|w| !prefix(w)).unwrap_or_default();
    word.rsplit(['/', '\\']).next().unwrap_or_default()
}

/// `Some(true)` for a rustup install that leaves the profile alone,
/// `Some(false)` for one that edits it, `None` for any other command.
fn rustup_install(command: &str) -> Option<bool> {
    let segments: Vec<&str> = command.split('|').collect();
    let script = |s: &&str| {
        program(s) != "echo" && (s.contains("sh.rustup.rs") || s.contains("rustup-init.sh"))
    };
    let from = segments.iter().position(script).or_else(|| {
        segments
            .iter()
            .position(|s| program(s).starts_with("rustup-init"))
    })?;
    Some(segments[from..].iter().any(|s| words(s).any(|w| w == FLAG)))
}

/// Every rustup install in one workflow: the command, and whether it passes.
fn installs(workflow: &str) -> Vec<(String, bool)> {
    let doc: Value = serde_yaml_ng::from_str(workflow).expect("workflow parses");
    let jobs = doc["jobs"].as_mapping().into_iter().flatten();
    jobs.flat_map(|(_, job)| job["steps"].as_sequence().into_iter().flatten())
        .filter_map(|step| step["run"].as_str())
        .flat_map(commands)
        .filter_map(|c| rustup_install(&c).map(|ok| (c, ok)))
        .collect()
}

#[test]
fn every_rustup_install_in_a_workflow_leaves_the_profile_alone() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows");
    let mut in_release = 0;
    let mut bad = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("read .github/workflows") {
        let path = entry.expect("dir entry").path();
        if !path.extension().is_some_and(|x| x == "yml" || x == "yaml") {
            continue;
        }
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        let found = installs(&std::fs::read_to_string(&path).expect("read workflow"));
        if file == "release.yml" {
            in_release = found.len();
        }
        let failed = found.into_iter().filter(|(_, ok)| !ok);
        bad.extend(failed.map(|(c, _)| format!("{file}: {c}")));
    }
    assert!(bad.is_empty(), "rustup install without {FLAG}:\n{bad:#?}");
    assert!(
        in_release > 0,
        "no rustup install found in release.yml, where the macOS legs install \
         one: this reader lost it, or the install moved and this test must follow"
    );
}

/// The reader must be able to fail, however the install is written.
#[test]
fn an_install_that_edits_the_profile_is_caught_in_every_spelling() {
    let verdicts = |run: &str| -> Vec<bool> {
        commands(run)
            .iter()
            .filter_map(|c| rustup_install(c))
            .collect()
    };
    for bad in [
        "curl -sSf https://sh.rustup.rs | sh -s -- -y",
        "curl -sSf https://sh.rustup.rs |\n  sh -s -- -y",
        "curl -sSf \\\n  https://sh.rustup.rs \\\n  | sh -s -- -y",
        "curl -sSfO https://example.invalid/rustup-init\n./rustup-init -y",
        "sudo sh ./rustup-init.sh -y",
        ".\\rustup-init.exe -y",
        "curl https://sh.rustup.rs | sh -s -- -y # --no-modify-path",
        "curl https://sh.rustup.rs | sh -s -- -y && echo --no-modify-path",
    ] {
        assert_eq!(verdicts(bad), [false], "{bad}");
    }
    for good in [
        "curl https://sh.rustup.rs |\n  sh -s -- -y --no-modify-path",
        "./rustup-init -y \\\n  --no-modify-path",
    ] {
        assert_eq!(verdicts(good), [true], "{good}");
    }
    let other = "chmod +x rustup-init\n# ./rustup-init -y\nrustup show";
    assert!(verdicts(other).is_empty());
}
