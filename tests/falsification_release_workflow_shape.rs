//! PMAT-166: falsification tests for the shape of the release workflows.
//!
//! WHAT THIS GUARDS. release.yml (self-hosted clean-room) is the sole
//! producer of a tag-triggered GitHub Release: it must create the release as
//! a DRAFT PRERELEASE right after the clean-room `verify` gate, record
//! whether THIS run created it, assert `prerelease=true draft=true` for a
//! run that created it, and only un-draft it (assert
//! `prerelease=true draft=false`) once every asset job (`build-binaries`,
//! `checksums`, `dist-artifacts`) has finished. binary-release.yml (PMAT-170)
//! is the manual backfill path only — it must never fire on `push` or
//! `release` (that raced release.yml on the same tag: overlapping Linux
//! targets, clobbered SHA256SUMS), and its backfill release is a prerelease
//! too.
//!
//! PMAT-230's two rules about FIXED PATHS on these non-ephemeral runners —
//! every `gh release download` overwriting what the previous release left,
//! and every fixed `/tmp` directory being cleared before it is written —
//! live in the sibling binary `falsification_release_workflow_fixed_paths.rs`.
//! They were written here and moved out when this file crossed the repository's
//! 500-line ceiling; the split is by subject, not by convenience.
//!
//! Each test below asserts one rule from the PMAT-166 ticket, named in its
//! function name and panic message, by reading the workflow YAML at
//! `env!("CARGO_MANIFEST_DIR")` — the same bytes GitHub Actions parses —
//! rather than trusting a description of what the file is supposed to say.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

// Rule 2's scan helpers (kept out of this file for the 500-line ratchet).
#[path = "common/release_write_scan.rs"]
mod release_write_scan;
use release_write_scan::{has_v_star_tag_trigger, release_write_findings};

fn manifest_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn workflows_dir() -> PathBuf {
    manifest_dir().join(".github/workflows")
}

fn read(rel: &str) -> String {
    let p = manifest_dir().join(rel);
    fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()))
}

fn yaml(rel: &str) -> serde_yaml_ng::Value {
    let text = read(rel);
    serde_yaml_ng::from_str(&text).unwrap_or_else(|e| panic!("parse {rel} as YAML: {e}"))
}

/// Every `.yml` workflow file under `.github/workflows/`.
fn all_workflow_files() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(workflows_dir())
        .expect("read .github/workflows")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("yml"))
        .collect();
    out.sort();
    out
}

/// Slice out one top-level job's block (2-space-indented `name:` key up to,
/// but not including, the next 2-space-indented key or EOF). Jobs in both
/// release.yml and binary-release.yml are declared at exactly this
/// indentation, so this is a reliable way to scope a check to one job
/// without a full GitHub-Actions-aware YAML schema.
fn job_block<'a>(text: &'a str, job_name: &str) -> &'a str {
    let marker = format!("\n  {job_name}:\n");
    let start = text
        .find(&marker)
        .unwrap_or_else(|| panic!("no job named `{job_name}` found"));
    let body_start = start + 1; // skip the leading \n so we search from the header line
    let rest = &text[body_start..];
    // Find the next line that starts a new 2-space-indented top-level key
    // (i.e. `  word` with no further leading whitespace), searching after
    // the job's own header line.
    let after_header = rest.find('\n').map(|i| i + 1).unwrap_or(rest.len());
    let tail = &rest[after_header..];
    let end = tail
        .match_indices('\n')
        .find(|(i, _)| {
            let line_start = i + 1;
            if line_start >= tail.len() {
                return false;
            }
            let remainder = &tail[line_start..];
            let is_top_level_key = remainder.starts_with("  ")
                && !remainder.starts_with("   ")
                && remainder
                    .as_bytes()
                    .get(2)
                    .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_' || *b == b'-');
            is_top_level_key
        })
        .map(|(i, _)| after_header + i + 1)
        .unwrap_or(rest.len());
    &rest[..end]
}

/// Slice out one step's block within an already-sliced job block, by its
/// `- name: <name>` line, up to the next `- name:` step or the end of the
/// job block.
fn step_block<'a>(job_text: &'a str, step_name: &str) -> &'a str {
    let marker = format!("- name: {step_name}");
    let start = job_text
        .find(&marker)
        .unwrap_or_else(|| panic!("no step named `{step_name}` found in job block"));
    let rest = &job_text[start..];
    let end = rest[marker.len()..]
        .find("- name:")
        .map(|i| marker.len() + i)
        .unwrap_or(rest.len());
    &rest[..end]
}

fn non_comment_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|l| !l.trim_start().starts_with('#'))
}

// ---------------------------------------------------------------------
// Rule 1: binary-release.yml's `on` mapping is exactly {workflow_dispatch}.
// ---------------------------------------------------------------------
#[test]
fn rule1_binary_release_fires_only_on_workflow_dispatch() {
    let doc = yaml(".github/workflows/binary-release.yml");
    let on = doc
        .get("on")
        .unwrap_or_else(|| panic!("binary-release.yml has no `on` key"));
    let on_map = on
        .as_mapping()
        .unwrap_or_else(|| panic!("binary-release.yml's `on` is not a mapping: {on:?}"));
    let keys: BTreeSet<String> = on_map
        .keys()
        .map(|k| k.as_str().expect("on-key is a string").to_string())
        .collect();
    let expected: BTreeSet<String> = ["workflow_dispatch".to_string()].into_iter().collect();
    assert_eq!(
        keys, expected,
        "PMAT-166 rule 1: binary-release.yml's `on` mapping must be exactly \
         {{workflow_dispatch}} (no push, no release — PMAT-170 removed both \
         to stop the same-tag race with release.yml) — got {keys:?}"
    );
}

// ---------------------------------------------------------------------
// Rule 2: release.yml is the only workflow that creates or uploads a release
// on a `v*` tag; other `v*`-triggered workflows (PMAT-604) are read-only.
// ---------------------------------------------------------------------

#[test]
fn rule2_release_yml_is_the_only_v_star_tag_push_producer() {
    let mut triggered: Vec<String> = Vec::new();
    let mut violations: Vec<String> = Vec::new();
    for path in all_workflow_files() {
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"));
        let doc: serde_yaml_ng::Value = match serde_yaml_ng::from_str(&text) {
            Ok(d) => d,
            Err(_) => continue,
        };
        if !has_v_star_tag_trigger(&doc) {
            continue;
        }
        let name = path
            .file_name()
            .expect("workflow file has a name")
            .to_string_lossy()
            .to_string();
        if name != "release.yml" {
            let f = release_write_findings(&text);
            if !f.is_empty() {
                violations.push(format!("{name}: {}", f.join(", ")));
            }
        }
        triggered.push(name);
    }
    assert!(
        triggered.iter().any(|n| n == "release.yml"),
        "PMAT-166 rule 2: release.yml must itself trigger on on.push.tags 'v*' — found {triggered:?}"
    );
    assert!(
        violations.is_empty(),
        "PMAT-166 rule 2: release.yml must be the ONLY workflow that creates or \
         uploads a GitHub release on a 'v*' tag; other 'v*'-triggered workflows must \
         be read-only consumers (no gh release create/upload/edit, no release-upload \
         action, no `contents: write`) — found {violations:?}"
    );
}

// ---------------------------------------------------------------------
// Rule 3: create-release creates a draft prerelease and records `created`.
// ---------------------------------------------------------------------
#[test]
fn rule3_create_release_step_creates_a_draft_prerelease_and_records_created() {
    let text = read(".github/workflows/release.yml");
    let job = job_block(&text, "create-release");

    assert!(
        job.contains("outputs:") && job.contains("created: ${{ steps.create.outputs.created }}"),
        "PMAT-166 rule 3: the `create-release` job must expose \
         `outputs.created` sourced from `steps.create.outputs.created`:\n{job}"
    );

    let create_step = step_block(job, "Create or update GitHub Release");
    for needle in ["--draft", "--verify-tag"] {
        assert!(
            create_step.contains(needle),
            "PMAT-166 rule 3: the `gh release create` invocation in \
             create-release must carry `{needle}`:\n{create_step}"
        );
    }
    assert!(
        !create_step.contains("--prerelease") && !create_step.contains("--latest"),
        "FS-1540 rule 3: create-release makes a FULL draft; Latest is set only at publish:\n{create_step}"
    );
    assert!(
        create_step.contains("gh release create"),
        "PMAT-166 rule 3: create-release must actually invoke `gh release create`:\n{create_step}"
    );
    for needle in [
        "echo \"created=true\" >> \"$GITHUB_OUTPUT\"",
        "echo \"created=false\" >> \"$GITHUB_OUTPUT\"",
    ] {
        assert!(
            create_step.contains(needle),
            "PMAT-166 rule 3: the create step must write `{needle}`:\n{create_step}"
        );
    }
}

// ---------------------------------------------------------------------
// Rule 4: the assert step requires the exact draft-prerelease string, gated
// on `steps.create.outputs.created`.
// ---------------------------------------------------------------------
#[test]
fn rule4_assert_step_requires_exact_draft_prerelease_string_when_created() {
    let text = read(".github/workflows/release.yml");
    let job = job_block(&text, "create-release");
    let assert_step = step_block(
        job,
        "Assert the release this run created is a draft prerelease",
    );

    assert!(
        assert_step.contains("prerelease=false draft=true"),
        "PMAT-166 rule 4: the assert step must require the exact string \
         `prerelease=false draft=true`:\n{assert_step}"
    );
    assert!(
        assert_step.contains("steps.create.outputs.created"),
        "PMAT-166 rule 4: the `prerelease=false draft=true` assertion must be \
         gated on `steps.create.outputs.created` (only a release THIS run \
         created is asserted; a pre-existing release is left alone):\n{assert_step}"
    );
}

// ---------------------------------------------------------------------
// Rule 5: publish-release un-drafts only after every asset job, asserts the
// published state.
// ---------------------------------------------------------------------
#[test]
fn rule5_publish_release_job_shape() {
    let text = read(".github/workflows/release.yml");
    let job = job_block(&text, "publish-release");

    for needed in [
        "verify",
        "create-release",
        "build-binaries",
        "checksums",
        "dist-artifacts",
    ] {
        assert!(
            job.contains(needed),
            "PMAT-166 rule 5: publish-release's `needs` must include `{needed}`:\n{job}"
        );
    }
    assert!(
        job.contains("needs:"),
        "PMAT-166 rule 5: publish-release must declare `needs:`:\n{job}"
    );

    assert!(
        job.contains("always()"),
        "PMAT-166 rule 5: publish-release's `if` must contain `always()` \
         (it must still run to report state even when an asset job failed):\n{job}"
    );
    assert!(
        job.contains("!contains(needs.*.result, 'failure')"),
        "PMAT-166 rule 5: publish-release's `if` must contain \
         `!contains(needs.*.result, 'failure')`:\n{job}"
    );

    let live: Vec<&str> = non_comment_lines(job).collect();
    let edit_line = live
        .iter()
        .find(|l| l.contains("gh release edit"))
        .expect("FS-1540 rule 5: no live `gh release edit` line");
    for t in ["--draft=false", "--prerelease=false", "--latest"] {
        assert!(
            edit_line.split_whitespace().any(|x| x == t),
            "FS-1540 rule 5: the live `gh release edit` line lacks `{t}`: {edit_line}"
        );
    }
    let live = live.join("\n");
    // Table: (fragment that MUST be on a live line, why). The end-state and
    // Latest gates are unconditional, so none of them may hang off a local flag.
    let must: [(&str, &str); 6] = [
        (
            "\"prerelease=false draft=true\")",
            "promote only a plain draft, never a prerelease+draft",
        ),
        (
            "\"prerelease=false draft=false\") ;;",
            "end state is a full published release",
        ),
        (
            "gh api \"repos/${{ github.repository }}/releases/latest\" --jq .tag_name)\"",
            "Latest is read, errors not swallowed",
        ),
        ("sort -V", "Latest must be this tag or newer"),
        (
            "[ -z \"$latest\" ] || [ \"$newest\" != \"$latest\" ]",
            "empty or older Latest fails",
        ),
        (
            "::error::releases/latest is",
            "the Latest failure is reported",
        ),
    ];
    for (frag, why) in must {
        assert!(
            live.contains(frag),
            "FS-1540 rule 5: missing `{frag}` ({why}):\n{job}"
        );
    }
    let banned: [(&str, &str); 5] = [
        ("promoted", "no local flag may gate an end-state check"),
        ("*\"draft=true\"", "a glob also promotes prerelease+draft"),
        (
            "*\"prerelease=true\"*",
            "never promote an existing prerelease",
        ),
        ("|| true", "an API error must fail the job"),
        ("2>/dev/null", "an API error must not be hidden"),
    ];
    for (frag, why) in banned {
        assert!(
            !live.contains(frag),
            "FS-1540 rule 5: `{frag}` is banned ({why}):\n{job}"
        );
    }
    // The Latest compare is followed by an `exit 1` inside the same `if`.
    let cmp = live
        .lines()
        .position(|l| l.contains("[ \"$newest\" != \"$latest\" ]"))
        .expect("FS-1540 rule 5: no Latest compare");
    let tail: Vec<&str> = live.lines().skip(cmp + 1).take(3).collect();
    assert!(
        tail.iter().any(|l| l.trim() == "exit 1") && tail.iter().any(|l| l.trim() == "fi"),
        "FS-1540 rule 5: the Latest compare must `exit 1` inside its if:\n{job}"
    );
    // PMAT-232 REPLACES PMAT-166's `prerelease=true draft=false` ASSERTION.
    //
    // The old one could only ever run for a release THIS run created, because
    // both the edit and the assertion were guarded by
    // `needs.create-release.outputs.created`. The v1.28.0 release is what that
    // cost: the run that created the release died in dist-artifacts, and the
    // re-dispatch that carried the fix reported success while doing nothing,
    // leaving a draft nobody but its author could see. A release whose creating
    // run fails after `create-release` could never be published at all.
    //
    // The property is now the one that matters and it is unconditional: after
    // this job the release is not a draft. `prerelease=true` is deliberately
    // NOT asserted here, because a re-dispatch over a release an operator has
    // already promoted to a full release must leave it promoted — that is what
    // `draft=true` gating the edit protects — and rule 4 already asserts
    // `prerelease=true draft=true` for a run that creates one.
    let code = job
        .split("run: |")
        .nth(1)
        .expect("PMAT-232 rule 5: publish-release has no `run:` block");
    // The edit is conditional on the release being a draft, and the check
    // comes BEFORE it: otherwise a re-dispatch over a release an operator has
    // promoted to a full release demotes it back to a prerelease. Measured —
    // an earlier version of this rule was satisfied by the `--draft=false` in
    // the edit command itself and stayed green through both mutations.
    let edit = code
        .find("gh release edit")
        .expect("PMAT-232 rule 5: publish-release no longer runs `gh release edit`");
    let guard = code.find("draft=true").unwrap_or(usize::MAX);
    assert!(
        guard < edit,
        "PMAT-232 rule 5: publish-release edits the release without first testing \
         that it IS a draft, so a re-dispatch over a release already promoted to a \
         full release demotes it back to a prerelease:\n{job}"
    );
    // And it FAILS when the release is still a draft at the end. A job that
    // reports success while doing nothing is the whole of PMAT-232.
    assert!(
        code[edit..].contains("draft=false")
            && code.contains("::error::")
            && code.contains("exit 1"),
        "PMAT-232 rule 5: publish-release must re-read the release after the edit \
         and exit non-zero with an ::error:: if it is still a draft:\n{job}"
    );
    for guard in ["needs.create-release.outputs.created", "outputs.created"] {
        assert!(
            !code.contains(guard),
            "PMAT-232 rule 5: publish-release gates on `{guard}`. That is the \
             defect this rule exists for: a release created by an earlier, failed \
             run is left a draft for ever, and the job reports success while doing \
             nothing. Publish whatever is still a draft, and assert the end state \
             unconditionally:\n{job}"
        );
    }
}

// ---------------------------------------------------------------------
// Rule 6: no workflow does its own crates.io publish or bypasses failures
// with continue-on-error, except mutation.yml's known, unrelated case.
// ---------------------------------------------------------------------
#[test]
fn rule6_no_stray_publish_or_swallowed_failure_outside_mutation_yml() {
    for path in all_workflow_files() {
        let file_name = path
            .file_name()
            .expect("workflow file has a name")
            .to_string_lossy()
            .to_string();
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"));

        for line in non_comment_lines(&text) {
            assert!(
                !line.contains("cargo publish"),
                "PMAT-166 rule 6: {file_name} runs `cargo publish` outside a \
                 comment — crates.io publish is deliberately manual \
                 (release.yml's own comment explains why), no workflow may \
                 do it: {line}"
            );
            assert!(
                !line.contains("CARGO_REGISTRY_TOKEN"),
                "PMAT-166 rule 6: {file_name} references CARGO_REGISTRY_TOKEN \
                 — no workflow publishes to crates.io: {line}"
            );
            if line.contains("continue-on-error") && file_name != "mutation.yml" {
                panic!(
                    "PMAT-166 rule 6: {file_name} uses `continue-on-error` — \
                     the only known, accepted case is mutation.yml (its \
                     mutation-testing step is advisory and not \
                     release-relevant); every other workflow must fail \
                     closed: {line}"
                );
            }
        }
    }
}

// ---------------------------------------------------------------------
// Rule 7: binary-release.yml's concurrency group is keyed on inputs.tag
// alone, and its backfill release is a prerelease too.
// ---------------------------------------------------------------------
#[test]
fn rule7_binary_release_concurrency_and_backfill_prerelease() {
    let text = read(".github/workflows/binary-release.yml");
    assert!(
        text.contains("group: binary-release-${{ inputs.tag }}"),
        "PMAT-166 rule 7: binary-release.yml's concurrency group must be \
         exactly `binary-release-${{{{ inputs.tag }}}}` (keyed on the \
         dispatch input alone, not github.event.release.tag_name or \
         github.ref_name — those no longer exist now that push/release \
         triggers are gone):\n{text}"
    );

    // Live (non-comment) lines only: a comment cannot satisfy any assert below.
    let live_of = |name: &str| -> String {
        non_comment_lines(&job_block(&text, name))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let ensure = live_of("ensure-release");
    let publish = live_of("publish-backfill");
    let summary = live_of("summary");

    // Table: (job text, fragment that MUST be on a live line, why).
    let must: [(&str, &str, &str); 24] = [
        (&ensure, "owned: ${{ steps.create.outputs.owned }}", "owned output wired"),
        (&ensure, "latest_before: ${{ steps.create.outputs.latest_before }}", "latest_before output wired"),
        (&ensure, "latest_before=\"$(gh api \"repos/$REPO/releases/latest\" --jq .tag_name)\"", "latest_before is read, error not swallowed"),
        (&ensure, "[ -n \"$latest_before\" ] || { echo \"::error::releases/latest is empty\"; exit 1; }", "empty latest_before fails"),
        (&ensure, "echo \"latest_before=$latest_before\" >> \"$GITHUB_OUTPUT\"", "latest_before is exported"),
        (&ensure, "echo \"owned=false\" >> \"$GITHUB_OUTPUT\"", "owned defaults false"),
        (&ensure, "gh release list --repo \"$REPO\" --limit 1000 --json tagName,isDraft,isPrerelease", "one read of draft AND prerelease state"),
        (&ensure, "\"prerelease=false draft=true\")", "only a plain draft is finished"),
        (&ensure, "\"prerelease=true draft=true\")", "a prerelease draft is refused"),
        (&ensure, "never promotes one", "the refusal is reported"),
        (&ensure, "\"\")", "an absent release is created"),
        (&ensure, "gh release create \"$TAG\"", "create"),
        (&ensure, "TAG: ${{ steps.tag.outputs.tag }}", "tag via env"),
        (&publish, "TAG: ${{ needs.ensure-release.outputs.tag }}", "tag via env"),
        (&publish, "LATEST_BEFORE: ${{ needs.ensure-release.outputs.latest_before }}", "latest_before via env"),
        (&publish, "gh release edit \"$TAG\" --draft=false --prerelease=false --latest=false --repo \"$REPO\"", "un-draft, never Latest"),
        (&publish, "[ \"$state\" = \"draft=false prerelease=false\" ] || { echo \"::error::$TAG is $state\"; exit 1; }", "post-edit state is asserted"),
        (&publish, "latest=\"$(gh api \"repos/$REPO/releases/latest\" --jq .tag_name)\"", "Latest re-read, error not swallowed"),
        (&publish, "if [ -z \"$latest\" ] || [ \"$latest\" != \"$LATEST_BEFORE\" ]; then", "Latest invariance"),
        (&publish, "timeout-minutes:", "bounded"),
        (&publish, "needs: [ensure-release, build, checksums]", "waits for assets"),
        (&publish, "if: needs.ensure-release.outputs.owned == 'true' && needs.build.result == 'success' && needs.checksums.result == 'success'", "fail-closed if"),
        (&summary, "needs: [ensure-release, build, publish-backfill]", "summary waits"),
        (&ensure, "--latest=false", "backfill is never Latest"),
    ];
    for (body, frag, why) in must {
        assert!(
            body.contains(frag),
            "FS-1540 rule 7: missing `{frag}` ({why})"
        );
    }
    // Banned in either job: swallowed errors, a `--prerelease` flag, a bare
    // `--latest`, and the old isDraft-only read.
    for (name, body) in [("ensure-release", &ensure), ("publish-backfill", &publish)] {
        for banned in [
            "|| true",
            "|| echo",
            "2>/dev/null",
            "--prerelease \\",
            "--json isDraft --jq",
            "${{ needs.ensure-release.outputs.tag }}\"",
            "${{ steps.tag.outputs.tag }}\"",
        ] {
            assert!(
                !body.contains(banned),
                "FS-1540 rule 7: `{banned}` in {name}"
            );
        }
        for l in body
            .lines()
            .filter(|l| l.contains("gh release create") || l.contains("gh release edit"))
        {
            assert!(
                !l.split_whitespace().any(|x| x == "--latest"),
                "bare --latest in {name}: {l}"
            );
        }
        // No expression is interpolated into run: text; env: lines only.
        for l in body.lines().filter(|l| l.contains("${{")) {
            let t = l.trim_start();
            assert!(
                t.starts_with("TAG:")
                    || t.starts_with("INPUT_TAG:")
                    || t.starts_with("REPO:")
                    || t.starts_with("LATEST_BEFORE:")
                    || t.starts_with("GH_TOKEN:")
                    || t.starts_with("owned:")
                    || t.starts_with("latest_before:")
                    || t.starts_with("tag:")
                    || t.starts_with("if:")
                    || t.starts_with("name:"),
                "FS-1540 rule 7: `${{{{` interpolated into a script line in {name}: {l}"
            );
        }
    }
    // Both `exit 1`s after the Latest compare, and the create sits in the "" arm.
    let cmp = publish
        .lines()
        .position(|l| l.contains("if [ -z \"$latest\" ]"))
        .expect("FS-1540 rule 7: no invariance compare");
    assert!(
        publish
            .lines()
            .skip(cmp + 1)
            .take(3)
            .any(|l| l.trim() == "exit 1"),
        "FS-1540 rule 7: the invariance compare must `exit 1`"
    );
    let arm = ensure
        .lines()
        .position(|l| l.trim() == "\"\")")
        .expect("no empty arm");
    let create = ensure
        .lines()
        .position(|l| l.contains("gh release create"))
        .expect("no create");
    assert!(
        create > arm,
        "FS-1540 rule 7: create must sit in the absent-release arm"
    );
}

/// RULE 8 (PMAT-208): the dist job must not read the public download URL while
/// the release it describes is still a draft.
///
/// The 1.26.0 run uploaded all thirteen assets and then failed here:
///
/// ```text
/// error: cannot resolve checksums for release asset(s) forjar-1.26.0-x86_64-unknown-linux-gnu.tar.gz, ...
/// ```
///
/// `forjar dist` resolves checksums from
/// `https://github.com/<repo>/releases/download/<tag>/<asset>`, and GitHub does
/// not serve that path for a draft — which the release is until
/// `publish-release` un-drafts it, by the design RULE 3 pins. So the checksums
/// have to arrive over the authenticated API instead, and the dist step has to
/// be told to use them: `gh release download --pattern SHA256SUMS` before it,
/// `--checksums-file` on it. Both halves are asserted, and so is their order —
/// a fetch after the step that needs it would be no fetch at all.
#[test]
fn rule8_dist_artifacts_takes_its_checksums_from_the_api_not_the_public_url() {
    let wf = read(".github/workflows/release.yml");
    // Slice the job by LINES: a naive split on a two-space indent ends the job
    // at the first comment written at that indent, which is inside it.
    //
    // COMMENT LINES ARE DROPPED. The step is documented in prose that names
    // `gh release download` and `--checksums-file`, so a search over the raw
    // text finds the explanation and passes with the command deleted — measured:
    // removing the `--checksums-file` argument left all eight rules green.
    // What this rule pins is the COMMAND, so the command is all it reads.
    let mut job = String::new();
    let mut inside = false;
    for line in wf.lines() {
        if line.starts_with("  dist-artifacts:") {
            inside = true;
            continue;
        }
        if inside
            && line.len() > 2
            && line.starts_with("  ")
            && !line.starts_with("   ")
            && !line.trim_start().starts_with('#')
            && line.trim_end().ends_with(':')
        {
            break;
        }
        if inside && !line.trim_start().starts_with('#') {
            job.push_str(line);
            job.push('\n');
        }
    }
    assert!(
        !job.is_empty(),
        "RULE 8: release.yml has no dist-artifacts job"
    );
    let job = job.as_str();
    // Every window below is clamped: a job shorter than the window would
    // otherwise panic on the slice instead of naming the rule that failed.
    let window = |from: usize, n: usize| &job[from..(from + n).min(job.len())];

    let fetch = job
        .find("gh release download")
        .expect("RULE 8: dist-artifacts never fetches the checksums over the API");
    assert!(
        window(fetch, 400).contains("--pattern SHA256SUMS"),
        "RULE 8: the fetch does not ask for SHA256SUMS: {}",
        window(fetch, 200)
    );

    let dist = job
        .find("dist \\")
        .or_else(|| job.find("-- dist"))
        .expect("RULE 8: dist-artifacts no longer runs `forjar dist`");
    assert!(
        job[dist..].contains("--checksums-file"),
        "RULE 8: the dist step does not pass --checksums-file, so it reads the public \
         download URL and cannot see a draft release's assets: {}",
        window(dist, 300)
    );
    assert!(
        fetch < dist,
        "RULE 8: the checksums are fetched AFTER the step that needs them"
    );
}
