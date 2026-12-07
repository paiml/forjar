//! Who may hold `/releases/latest`: the publish step of release.yml is RUN here
//! against a stub `gh`, so the branch taken is measured rather than grepped for.

use std::fs;
use std::path::Path;
use std::process::Command;

const STUB_GH: &str = r#"#!/usr/bin/env bash
cd "$STUB_DIR" || exit 9
case "$1 $2" in
  "release view") cat state ;;
  "release edit")
    echo "$*" >> edits
    echo "prerelease=false draft=false" > state
    for a in "$@"; do [ "$a" = "--latest" ] && echo "$3" > latest; done
    exit 0 ;;
  "api --paginate") cat published ;;
  "api repos/o/r/releases/latest") cat latest ;;
  *) echo "stub gh: unexpected $*" >&2; exit 9 ;;
esac
"#;

fn release_yml() -> serde_yaml_ng::Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/release.yml");
    let text = fs::read_to_string(p).expect("read release.yml");
    serde_yaml_ng::from_str(&text).expect("parse release.yml")
}

struct Outcome {
    ok: bool,
    edits: String,
    latest: String,
    log: String,
}

/// Run publish-release's script for `tag`, given the release's own `state`, the
/// published tag names, and where `/releases/latest` points beforehand.
fn publish(tag: &str, state: &str, published: &[&str], latest: &str) -> Outcome {
    let doc = release_yml();
    let script = doc["jobs"]["publish-release"]["steps"][0]["run"]
        .as_str()
        .expect("publish-release's first step has a run script")
        .replace("${{ github.repository }}", "o/r");

    let dir = tempfile::tempdir().expect("tempdir");
    let d = dir.path();
    fs::write(d.join("state"), format!("{state}\n")).expect("state");
    fs::write(d.join("published"), published.join("\n") + "\n").expect("published");
    fs::write(d.join("latest"), format!("{latest}\n")).expect("latest");
    fs::write(d.join("edits"), "").expect("edits");
    fs::write(d.join("step.sh"), script).expect("step");
    fs::write(d.join("gh"), STUB_GH).expect("gh");
    // A shell function, so no freshly written file has to be executed.
    let out = Command::new("bash")
        .arg("-c")
        .arg(r#"gh() { bash "$STUB_DIR/gh" "$@"; }; export -f gh; bash -e "$STUB_DIR/step.sh""#)
        .env("STUB_DIR", d)
        .env("RELEASE_TAG", tag)
        .output()
        .expect("run bash");

    let read = |f: &str| fs::read_to_string(d.join(f)).expect("read stub file");
    Outcome {
        ok: out.status.success(),
        edits: read("edits"),
        latest: read("latest").trim().to_string(),
        log: format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    }
}

const DRAFT: &str = "prerelease=false draft=true";
const FULL: &str = "prerelease=false draft=false";

#[test]
fn newest_stable_tag_takes_latest_by_version_order() {
    let o = publish("v1.10.0", DRAFT, &["v1.9.0", "v1.2.0"], "v1.9.0");
    assert!(o.ok, "{}", o.log);
    assert_eq!(o.latest, "v1.10.0", "{}", o.edits);
}

#[test]
fn older_tag_is_published_without_taking_latest() {
    let o = publish("v1.9.0", DRAFT, &["v1.10.0"], "v1.10.0");
    assert!(o.ok, "{}", o.log);
    assert!(o.edits.contains("--latest=false"), "{}", o.edits);
    assert_eq!(o.latest, "v1.10.0");
}

#[test]
fn older_tag_already_full_is_left_alone() {
    let o = publish("v1.9.0", FULL, &["v1.10.0", "v1.9.0"], "v1.10.0");
    assert!(o.ok, "{}", o.log);
    assert!(o.edits.is_empty(), "{}", o.edits);
}

#[test]
fn sub_crate_tag_never_takes_latest() {
    let tag = "v-forjar-contracts-0.31.2";
    let o = publish(tag, DRAFT, &["v1.10.0"], "v1.10.0");
    assert!(o.ok, "{}", o.log);
    assert!(o.edits.contains("--latest=false"), "{}", o.edits);
    assert_eq!(o.latest, "v1.10.0");
}

#[test]
fn newest_tag_already_full_repairs_a_stale_latest_pointer() {
    let o = publish("v1.10.0", FULL, &["v1.10.0", "v1.9.0"], "v1.9.0");
    assert!(o.ok, "{}", o.log);
    assert_eq!(o.latest, "v1.10.0", "{}", o.edits);
}

/// A `workflow_dispatch` run starts from a branch: without `ref:` every job would
/// build that branch and upload it to the tag's release. The one exception is the
/// guard-only checkout of the running workflow's commit (forjar#1757), which must
/// be followed by the guard and then replaced by the tag.
#[test]
fn every_checkout_in_release_yml_checks_out_the_tag() {
    const TAG_REF: &str = "refs/tags/${{ env.RELEASE_TAG }}";
    let doc = release_yml();
    let (mut seen, mut guards) = (0, 0);
    for (name, job) in doc["jobs"].as_mapping().expect("jobs") {
        let steps = job["steps"].as_sequence().cloned().unwrap_or_default();
        for (i, step) in steps.iter().enumerate() {
            let uses = step["uses"].as_str().unwrap_or_default();
            if !uses.starts_with("actions/checkout@") {
                continue;
            }
            let git_ref = step["with"]["ref"].as_str();
            if git_ref == Some("${{ github.sha }}") && name.as_str() == Some("verify") {
                guards += 1;
                let guard = steps[i + 1]["run"].as_str().unwrap_or_default();
                assert!(guard.contains("bash scripts/lint-dp1-dp5-release.sh"));
                assert_eq!(steps[i + 2]["with"]["ref"].as_str(), Some(TAG_REF));
                continue;
            }
            seen += 1;
            assert_eq!(
                git_ref,
                Some(TAG_REF),
                "checkout in job {name:?} does not check out the release tag"
            );
        }
    }
    assert_eq!(guards, 1, "expected one guard-only checkout");
    assert!(seen >= 3, "expected the three checkouts, found {seen}");
}
