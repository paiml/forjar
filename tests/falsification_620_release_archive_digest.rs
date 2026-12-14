//! #620 / #1550: each release target archive holds exactly one `forjar`
//! binary, and every archive gets a `.sha256` sidecar beside it.
//!
//! The packing step lives in `build-binaries` and the sidecar step lives in
//! `checksums`. The checker parses `release.yml` and compares, against the
//! values pinned below, the `if:` of the two archive jobs and the `if:` and
//! whole `run:` text of the three steps that build, digest and upload the
//! archives. Any edit to a pinned step fails the test, comments included,
//! until the pinned text is updated in the same change. Other steps in the
//! workflow are not pinned.

use serde_yaml_ng::Value;
use std::path::Path;

const PACK_STEP: &str = "Package binaries";
const DIGEST_STEP: &str = "Generate SHA256SUMS and per-asset sidecars";
const UPLOAD_STEP: &str = "Upload to GitHub Release";

/// The `if:` both archive jobs (`build-binaries`, `checksums`) carry.
const HAS_BINARIES_IF: &str = "needs.verify.outputs.has_binaries == 'true'";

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

/// Compares a node's `if:` with the pinned value; `None` means the key is absent.
fn check_if(node: &Value, label: &str, want: Option<&str>) -> Result<(), String> {
    let got: Option<String> = node.get("if").map(|v| match v {
        Value::String(s) => s.clone(),
        other => format!("{other:?}"),
    });
    if got.as_deref() == want {
        Ok(())
    } else {
        Err(format!(
            "{label}: 'if' field changed (pinned {want:?}, found {got:?})"
        ))
    }
}

/// Compares a step's `run:` text with the pinned text, byte for byte.
fn check_run(node: &Value, label: &str, want: &str) -> Result<(), String> {
    let got = node
        .get("run")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{label}: no string 'run' field"))?;
    if got == want {
        return Ok(());
    }
    let first_diff = got
        .lines()
        .zip(want.lines())
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| got.lines().count().min(want.lines().count()));
    Err(format!(
        "{label}: 'run' field changed from the pinned text (first difference at line {})",
        first_diff + 1
    ))
}

fn check_step(wf: &Value, job: &str, step: &str, run: &str) -> Result<(), String> {
    let node = step_node(wf, job, step)?;
    let label = format!("step '{step}' in job '{job}'");
    check_if(node, &label, None)?;
    check_run(node, &label, run)
}

/// Returns Err naming the first pinned field that no longer matches.
fn check_archive_contract(text: &str) -> Result<(), String> {
    let wf: Value = serde_yaml_ng::from_str(text).map_err(|e| format!("parse: {e}"))?;
    for job in ["build-binaries", "checksums"] {
        check_if(
            job_node(&wf, job)?,
            &format!("job '{job}'"),
            Some(HAS_BINARIES_IF),
        )?;
    }
    check_step(&wf, "build-binaries", PACK_STEP, PACK_RUN)?;
    check_step(&wf, "checksums", DIGEST_STEP, DIGEST_RUN)?;
    check_step(&wf, "checksums", UPLOAD_STEP, UPLOAD_RUN)?;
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
