//! `release.yml` ships the released package's binaries and no other member's.
//!
//! This crate has a binary of its own, which the release build step does not build. A list
//! taken over every workspace package names it, and packaging then fails in every build leg.
//! The two steps' `run:` scripts are read out of the workflow and run by bash over this
//! tree's `cargo metadata`, so what is judged is the text the release runs.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What a `v<x.y.z>` tag ships.
const SHIPPED: &str = "forjar";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// One step of `release.yml`, from its `- name:` line to the next step.
fn step(name: &str) -> String {
    let path = root().join(".github/workflows/release.yml");
    let text = fs::read_to_string(path).expect("release.yml is read");
    let (_, rest) = text
        .split_once(&format!("      - name: {name}\n"))
        .unwrap_or_else(|| panic!("release.yml has no step `{name}`"));
    rest.split("\n      - ").next().unwrap_or(rest).to_string()
}

/// Run a step's script as a `v<x.y.z>` release does (`crate_name` empty) or as a
/// `v-<crate>-<x.y.z>` one. Returns whether it passed, and what it wrote as outputs.
fn run(name: &str, crate_name: &str) -> (bool, String) {
    let step = step(name);
    let (_, body) = step.split_once("        run: |\n").expect("a run block");
    let script: String = body
        .lines()
        .take_while(|l| l.is_empty() || l.starts_with("          "))
        .map(|l| format!("{}\n", l.get(10..).unwrap_or("")))
        .collect();
    let file = format!("{}-{crate_name}.out", name.replace(' ', "-"));
    let outputs = Path::new(env!("CARGO_TARGET_TMPDIR")).join(file);
    fs::write(&outputs, "").expect("outputs file");
    let status = Command::new("bash")
        .args(["-e", "-c", &script])
        .env("CRATE_NAME", crate_name)
        .env("CARGO_NET_OFFLINE", "true")
        .env("GITHUB_OUTPUT", &outputs)
        .current_dir(root())
        .status()
        .expect("bash runs");
    let written = fs::read_to_string(&outputs).expect("outputs are read");
    (status.success(), written)
}

#[test]
fn the_release_lists_exactly_the_shipped_binaries() {
    // The empty name is a single-crate tag; the other is `v-forjar-<x.y.z>`.
    for crate_name in ["", SHIPPED] {
        let (passed, outputs) = run("Discover binary names", crate_name);
        assert!(passed, "the step failed for `{crate_name}`");
        assert_eq!(outputs, format!("names={SHIPPED}\n"), "`{crate_name}`");
        let (passed, outputs) = run("Detect binary targets", crate_name);
        assert!(passed, "the step failed for `{crate_name}`");
        assert_eq!(outputs, "has_binaries=true\n", "`{crate_name}`");
    }
}

#[test]
fn a_package_with_no_binary_fails_the_list_and_is_not_built() {
    let (passed, outputs) = run("Discover binary names", "forjar-contracts");
    assert!(!passed, "an empty list passed: {outputs}");
    assert_eq!(outputs, "");
    let (passed, outputs) = run("Detect binary targets", "forjar-contracts");
    assert!(passed, "the count step failed");
    assert_eq!(outputs, "has_binaries=false\n");
}

/// The runs above set `CRATE_NAME` themselves, so the workflow's own wiring is pinned here.
#[test]
fn both_steps_take_the_released_package_from_the_tag_parse() {
    for (name, source) in [
        ("Detect binary targets", "steps.parse"),
        ("Discover binary names", "needs.verify"),
    ] {
        let want = format!("CRATE_NAME: ${{{{ {source}.outputs.crate_name }}}}\n");
        assert!(step(name).contains(&want), "`{name}` lacks {want}");
    }
}
