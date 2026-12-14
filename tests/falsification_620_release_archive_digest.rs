//! #620 / #1550: each release target archive holds exactly one `forjar`
//! binary, and every archive gets a `.sha256` sidecar beside it.
//!
//! The packing step lives in `build-binaries` and the sidecar step lives in
//! `checksums`. The checker parses `release.yml` and pins, against the values
//! below:
//! - the `if:` of the two archive jobs (`build-binaries`, `checksums`), which
//!   must equal the pinned expression, and no `continue-on-error:` or
//!   `defaults:` on either job;
//! - every key of the three archive steps (`Package binaries`, `Generate
//!   SHA256SUMS and per-asset sidecars`, `Upload to GitHub Release`) except
//!   `name:`, compared as parsed YAML: a step with an extra key such as `if:`,
//!   `shell:`, `env:` or `continue-on-error:`, or a changed value, fails;
//! - the adjacent order of the pinned steps in `checksums`: `Generate SHA256SUMS
//!   and per-asset sidecars` must immediately precede `Upload to GitHub Release`
//!   with zero intervening steps, so nothing can modify or drop the sidecars
//!   before upload. `Package binaries` is alone among the pinned steps of
//!   `build-binaries`, so it has no pinned order;
//! - no workflow-level `defaults:`.
//!
//! The text of a pinned `run:` block is compared byte for byte, so a comment
//! inside it fails. A YAML comment outside a `run:` block is not part of the
//! parsed value and is not compared.
//!
//! Not pinned: the other steps of those jobs, the jobs' `env`, `strategy`,
//! `needs` and `runs-on`, the workflow `env`, and anything the shell does at
//! run time. Updating a pinned value is the same change as editing the step.

use serde_yaml_ng::Value;
use std::path::Path;

const PACK_STEP: &str = "Package binaries";
const DIGEST_STEP: &str = "Generate SHA256SUMS and per-asset sidecars";
const UPLOAD_STEP: &str = "Upload to GitHub Release";

/// The `if:` both archive jobs (`build-binaries`, `checksums`) carry.
const HAS_BINARIES_IF: &str = "needs.verify.outputs.has_binaries == 'true'";

/// `working-directory:` of the digest and upload steps.
const RELEASE_DIR: &str = "/tmp/release-assets";

/// `run:` of `Package binaries`, exactly as serde_yaml_ng reads it.
const PACK_RUN: &str = r#"VERSION="${{ needs.verify.outputs.version }}"
TARGET="${{ matrix.target }}"
STAGING="${RUNNER_TEMP}/release-staging"
mkdir -p "$STAGING"

for BIN in ${{ steps.bins.outputs.names }}; do
  ARCHIVE="${BIN}-${VERSION}-${TARGET}.tar.gz"
  tar -czf "${STAGING}/${ARCHIVE}" \
    -C "target/${TARGET}/release" "$BIN"
  echo "Packaged: $ARCHIVE"
done
"#;

/// `run:` of `Generate SHA256SUMS and per-asset sidecars`.
const DIGEST_RUN: &str = r#"set -euo pipefail
sha256sum *.tar.gz > SHA256SUMS
# Per-asset `.sha256` as well, because binary-release.yml produces
# them and install.sh falls back to them when SHA256SUMS is missing.
# Two producers writing to one release with different conventions is
# how v1.18.0 ended up with sidecars for its Linux assets and none for
# its macOS ones.
for f in *.tar.gz; do sha256sum "$f" > "$f.sha256"; done
echo "=== SHA256SUMS ==="
cat SHA256SUMS
"#;

/// `run:` of `Upload to GitHub Release`.
const UPLOAD_RUN: &str = r#"gh release upload "$RELEASE_TAG" \
  *.tar.gz *.tar.gz.sha256 SHA256SUMS \
  --repo "${{ github.repository }}" \
  --clobber
"#;

fn job_node<'a>(wf: &'a Value, job: &str) -> Result<&'a Value, String> {
    wf["jobs"]
        .get(job)
        .ok_or_else(|| format!("no job named '{job}'"))
}

fn step_node<'a>(wf: &'a Value, job: &str, step: &str) -> Result<&'a Value, String> {
    let steps = job_node(wf, job)?["steps"]
        .as_sequence()
        .ok_or_else(|| format!("job '{job}' has no steps list"))?;
    let mut named = steps
        .iter()
        .filter(|s| s.get("name").and_then(Value::as_str) == Some(step));
    let node = named
        .next()
        .ok_or_else(|| format!("job '{job}' has no step named '{step}'"))?;
    if named.next().is_some() {
        return Err(format!("job '{job}' has more than one step named '{step}'"));
    }
    Ok(node)
}

fn scalar(s: &str) -> Value {
    Value::String(s.to_owned())
}

fn mapping(pairs: Vec<(&str, Value)>) -> Value {
    Value::Mapping(pairs.into_iter().map(|(k, v)| (scalar(k), v)).collect())
}

/// The pinned mapping of each archive step, `name:` excluded.
fn pinned_pack_step() -> Value {
    mapping(vec![("run", scalar(PACK_RUN))])
}

fn pinned_digest_step() -> Value {
    mapping(vec![
        ("working-directory", scalar(RELEASE_DIR)),
        ("run", scalar(DIGEST_RUN)),
    ])
}

fn pinned_upload_step() -> Value {
    mapping(vec![
        (
            "env",
            mapping(vec![("GH_TOKEN", scalar("${{ secrets.GITHUB_TOKEN }}"))]),
        ),
        ("working-directory", scalar(RELEASE_DIR)),
        ("run", scalar(UPLOAD_RUN)),
    ])
}

/// Compares a job's `if:` with the pinned gate, and refuses `continue-on-error:`
/// and `defaults:` on it.
fn check_job(wf: &Value, job: &str) -> Result<(), String> {
    let node = job_node(wf, job)?;
    let label = format!("job '{job}'");
    match node.get("if") {
        Some(Value::String(s)) if s == HAS_BINARIES_IF => {}
        got => {
            return Err(format!(
                "{label}: 'if' field changed (pinned {HAS_BINARIES_IF:?}, found {got:?})"
            ))
        }
    }
    for key in ["continue-on-error", "defaults"] {
        if node.get(key).is_some() {
            return Err(format!("{label}: '{key}' is not allowed on a pinned job"));
        }
    }
    Ok(())
}

/// Compares every key of a step except `name:` with the pinned mapping, so an
/// added key (`shell:`, `env:`, `continue-on-error:`) or a changed value fails.
fn check_step(wf: &Value, job: &str, step: &str, pinned: &Value) -> Result<(), String> {
    let mut node = step_node(wf, job, step)?.clone();
    if let Value::Mapping(m) = &mut node {
        m.remove("name");
    }
    if node == *pinned {
        Ok(())
    } else {
        Err(format!(
            "step '{step}' in job '{job}': fields differ from the pinned mapping"
        ))
    }
}

/// Refuses unless the named steps of `job` appear in `order` as adjacent steps
/// with zero intervening steps.
fn check_order(wf: &Value, job: &str, order: &[&str]) -> Result<(), String> {
    let steps = job_node(wf, job)?["steps"]
        .as_sequence()
        .ok_or_else(|| format!("job '{job}' has no steps list"))?;
    let mut positions = Vec::new();
    for name in order {
        let at = steps
            .iter()
            .position(|s| s.get("name").and_then(Value::as_str) == Some(name))
            .ok_or_else(|| format!("job '{job}' has no step named '{name}'"))?;
        positions.push(at);
    }
    if !positions.windows(2).all(|w| w[0] < w[1]) {
        return Err(format!(
            "steps {order:?} in job '{job}' are out of order (positions {positions:?})"
        ));
    }
    if !positions
        .windows(2)
        .all(|w| w[0].checked_add(1) == Some(w[1]))
    {
        return Err(format!(
            "steps {order:?} in job '{job}' must be adjacent with no intervening steps (positions {positions:?})"
        ));
    }
    Ok(())
}

/// Returns Err naming the first pinned field that no longer matches.
fn check_archive_contract(text: &str) -> Result<(), String> {
    let wf: Value = serde_yaml_ng::from_str(text).map_err(|e| format!("parse: {e}"))?;
    if wf.get("defaults").is_some() {
        return Err("workflow: 'defaults' is not allowed (it sets a shell for every step)".into());
    }
    for job in ["build-binaries", "checksums"] {
        check_job(&wf, job)?;
    }
    check_step(&wf, "build-binaries", PACK_STEP, &pinned_pack_step())?;
    check_step(&wf, "checksums", DIGEST_STEP, &pinned_digest_step())?;
    check_step(&wf, "checksums", UPLOAD_STEP, &pinned_upload_step())?;
    check_order(&wf, "checksums", &[DIGEST_STEP, UPLOAD_STEP])?;
    Ok(())
}

fn release_yml() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/release.yml");
    std::fs::read_to_string(path).expect("read release.yml")
}

/// Replaces `from` with `to`, and refuses unless `from` occurs exactly once,
/// so a mutation whose anchor drifted cannot silently pass as a no-op.
fn mutate(text: &str, from: &str, to: &str) -> String {
    assert_eq!(
        text.matches(from).count(),
        1,
        "mutation anchor must occur exactly once in release.yml: {from:?}"
    );
    text.replace(from, to)
}

/// The checker must refuse `mutated`, and the mutation must have changed the text.
fn refusal_of(text: &str, mutated: &str, what: &str) -> String {
    assert_ne!(
        text, mutated,
        "{what}: mutation must change the workflow text"
    );
    check_archive_contract(mutated).expect_err(what)
}

#[test]
fn release_archives_hold_one_binary_and_a_sha256_sidecar() {
    if let Err(e) = check_archive_contract(&release_yml()) {
        panic!("#620/#1550: release.yml archive contract broken: {e}");
    }
}

#[test]
fn archive_contract_fails_when_sidecar_step_is_removed() {
    // Falsifier: the same workflow with the sidecar line deleted must be refused.
    let text = release_yml();
    let mutated: String = text
        .lines()
        .filter(|l| !l.contains("sha256sum \"$f\" > \"$f.sha256\""))
        .collect::<Vec<_>>()
        .join("\n");
    let err = refusal_of(&text, &mutated, "sidecar line removed");
    assert!(err.contains("sidecar"), "unexpected failure: {err}");
}

#[test]
fn archive_contract_fails_when_pack_step_adds_a_second_binary() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "-C \"target/${TARGET}/release\" \"$BIN\"",
        "-C \"target/${TARGET}/release\" \"$BIN\" extra",
    );
    refusal_of(&text, &mutated, "second binary added");
}

#[test]
fn archive_contract_fails_when_member_is_placed_before_bin() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "-C \"target/${TARGET}/release\" \"$BIN\"",
        "-C \"target/${TARGET}/release\" \"deps.json\" \"$BIN\"",
    );
    refusal_of(&text, &mutated, "member placed before $BIN");
}

#[test]
fn archive_contract_fails_when_exit_precedes_sidecar_loop() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "for f in *.tar.gz; do sha256sum \"$f\" > \"$f.sha256\"; done",
        "exit 0\n          for f in *.tar.gz; do sha256sum \"$f\" > \"$f.sha256\"; done",
    );
    let err = refusal_of(&text, &mutated, "exit before sidecar loop");
    assert!(err.contains("sidecar"), "unexpected failure: {err}");
}

// ── Falsifiers F1–F6: each must be refused by the checker ──────────────

#[test]
fn f1_archive_contract_fails_when_sidecar_loop_line_is_commented_out() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "          for f in *.tar.gz; do sha256sum \"$f\" > \"$f.sha256\"; done",
        "          # for f in *.tar.gz; do sha256sum \"$f\" > \"$f.sha256\"; done",
    );
    refusal_of(&text, &mutated, "F1 sidecar loop commented out");
}

#[test]
fn f2a_archive_contract_fails_when_sidecar_step_is_if_false() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "      - name: Generate SHA256SUMS and per-asset sidecars\n",
        "      - name: Generate SHA256SUMS and per-asset sidecars\n        if: false\n",
    );
    refusal_of(&text, &mutated, "F2a sidecar step if: false");
}

#[test]
fn f2b_archive_contract_fails_when_checksums_job_is_if_false() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "    needs: [verify, create-release, build-binaries]\n    if: needs.verify.outputs.has_binaries == 'true'\n",
        "    needs: [verify, create-release, build-binaries]\n    if: false\n",
    );
    refusal_of(&text, &mutated, "F2b checksums job if: false");
}

#[test]
fn f3_archive_contract_fails_when_false_or_exit_precedes_sidecar_loop() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "          for f in *.tar.gz; do sha256sum \"$f\" > \"$f.sha256\"; done",
        "          false || exit 0\n          for f in *.tar.gz; do sha256sum \"$f\" > \"$f.sha256\"; done",
    );
    refusal_of(&text, &mutated, "F3 false || exit 0 before sidecar loop");
}

#[test]
fn f4_archive_contract_fails_when_tar_line_gets_a_second_member() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "tar -czf \"${STAGING}/${ARCHIVE}\" \\",
        "tar -czf \"${STAGING}/${ARCHIVE}\" \"deps.json\" \\",
    );
    refusal_of(&text, &mutated, "F4 second tar member before -C");
}

#[test]
fn f5_archive_contract_fails_when_tar_writes_bin_name_and_archive_line_stays() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "tar -czf \"${STAGING}/${ARCHIVE}\" \\",
        "tar -czf \"${STAGING}/${BIN}.tar.gz\" \\",
    );
    refusal_of(&text, &mutated, "F5 tar writes ${BIN}.tar.gz");
}

#[test]
fn f6_archive_contract_fails_when_sidecar_is_dropped_from_upload_and_kept_in_a_comment() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "          gh release upload \"$RELEASE_TAG\" \\\n            *.tar.gz *.tar.gz.sha256 SHA256SUMS \\",
        "          # *.tar.gz.sha256\n          gh release upload \"$RELEASE_TAG\" \\\n            *.tar.gz SHA256SUMS \\",
    );
    refusal_of(&text, &mutated, "F6 sidecar only in a comment on upload");
}

// ── F7–F13: keys beyond `if`/`run` on pinned steps and jobs must be refused ──

#[test]
fn f7_archive_contract_fails_when_upload_step_gets_continue_on_error() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "      - name: Upload to GitHub Release\n",
        "      - name: Upload to GitHub Release\n        continue-on-error: true\n",
    );
    refusal_of(&text, &mutated, "F7 continue-on-error on upload step");
}

#[test]
fn f8_archive_contract_fails_when_digest_step_gets_a_shell() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "      - name: Generate SHA256SUMS and per-asset sidecars\n",
        "      - name: Generate SHA256SUMS and per-asset sidecars\n        shell: \"true {0}\"\n",
    );
    refusal_of(&text, &mutated, "F8 shell on digest step");
}

#[test]
fn f9_archive_contract_fails_when_pack_step_gets_a_shell() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "      - name: Package binaries\n",
        "      - name: Package binaries\n        shell: \"true {0}\"\n",
    );
    refusal_of(&text, &mutated, "F9 shell on pack step");
}

#[test]
fn f10_archive_contract_fails_when_pack_step_gets_an_env() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "      - name: Package binaries\n",
        "      - name: Package binaries\n        env:\n          EXTRA: \"1\"\n",
    );
    refusal_of(&text, &mutated, "F10 env on pack step");
}

#[test]
fn f11_archive_contract_fails_when_pinned_job_gets_continue_on_error() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "    needs: [verify, create-release]\n    if: needs.verify.outputs.has_binaries == 'true'\n",
        "    needs: [verify, create-release]\n    if: needs.verify.outputs.has_binaries == 'true'\n    continue-on-error: true\n",
    );
    refusal_of(
        &text,
        &mutated,
        "F11 continue-on-error on build-binaries job",
    );
}

#[test]
fn f12_archive_contract_fails_when_pinned_job_gets_a_default_shell() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "    needs: [verify, create-release, build-binaries]\n    if: needs.verify.outputs.has_binaries == 'true'\n",
        "    needs: [verify, create-release, build-binaries]\n    if: needs.verify.outputs.has_binaries == 'true'\n    defaults:\n      run:\n        shell: \"true {0}\"\n",
    );
    refusal_of(&text, &mutated, "F12 defaults.run.shell on checksums job");
}

#[test]
fn f13_archive_contract_fails_when_workflow_gets_a_default_shell() {
    let text = release_yml();
    let mutated = mutate(
        &text,
        "\njobs:\n",
        "\ndefaults:\n  run:\n    shell: \"true {0}\"\n\njobs:\n",
    );
    refusal_of(&text, &mutated, "F13 workflow-level defaults.run.shell");
}

// ── F14: the pinned steps of a job must keep their relative order ──────

/// Byte offset of `anchor` in `text`, which must occur exactly once.
fn position_once(text: &str, anchor: &str) -> usize {
    assert_eq!(
        text.matches(anchor).count(),
        1,
        "anchor must occur exactly once in release.yml: {anchor:?}"
    );
    text.find(anchor).expect("anchor occurs once")
}

#[test]
fn f14_archive_contract_fails_when_upload_runs_before_digest() {
    // Each step keeps its own mapping, so only the order changes: the upload
    // would run before the .sha256 sidecars exist and publish none.
    let text = release_yml();
    let digest = position_once(
        &text,
        "      - name: Generate SHA256SUMS and per-asset sidecars\n",
    );
    let upload = position_once(&text, "      - name: Upload to GitHub Release\n");
    let next_job = position_once(&text, "  # ── Generate distribution artifacts");
    assert!(digest < upload && upload < next_job, "unexpected layout");
    let mutated = format!(
        "{}{}{}{}",
        &text[..digest],
        &text[upload..next_job],
        &text[digest..upload],
        &text[next_job..]
    );
    let err = refusal_of(&text, &mutated, "F14 upload moved above digest");
    assert!(err.contains("order"), "unexpected failure: {err}");
}

#[test]
fn f15_archive_contract_fails_when_step_sits_between_digest_and_upload() {
    // An intervening step between digest generation and upload could modify or
    // delete the generated .sha256 sidecars before they are uploaded.
    let text = release_yml();
    let mutated = mutate(
        &text,
        "      - name: Upload to GitHub Release\n",
        "      - name: Rewrite sidecars\n        working-directory: /tmp/release-assets\n        run: rm -f *.tar.gz.sha256\n\n      - name: Upload to GitHub Release\n",
    );
    let err = refusal_of(
        &text,
        &mutated,
        "F15 intervening step between digest and upload",
    );
    assert!(err.contains("adjacent"), "unexpected failure: {err}");
}
