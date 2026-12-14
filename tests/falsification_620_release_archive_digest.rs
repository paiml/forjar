//! #620 / #1550: each release target archive holds exactly one `forjar`
//! binary, and every archive gets a `.sha256` sidecar beside it.
//!
//! The packing step lives in `build-binaries` and the sidecar step lives in
//! `checksums`. Both are checked by reading the step `run:` text out of the
//! parsed workflow, so the test fails if either step is removed or reworded
//! in a way that drops the behaviour.

use serde_yaml_ng::Value;
use std::path::Path;

const PACK_STEP: &str = "Package binaries";
const DIGEST_STEP: &str = "Generate SHA256SUMS and per-asset sidecars";
const UPLOAD_STEP: &str = "Upload to GitHub Release";

fn step_run<'a>(wf: &'a Value, job: &str, step: &str) -> Option<&'a str> {
    wf["jobs"][job]["steps"]
        .as_sequence()?
        .iter()
        .find(|s| s.get("name").and_then(Value::as_str) == Some(step))?
        .get("run")?
        .as_str()
}

/// Returns Err describing the first missing piece of the archive contract.
fn check_archive_contract(text: &str) -> Result<(), String> {
    let wf: Value = serde_yaml_ng::from_str(text).map_err(|e| format!("parse: {e}"))?;

    let pack = step_run(&wf, "build-binaries", PACK_STEP)
        .ok_or_else(|| format!("build-binaries has no step named '{PACK_STEP}'"))?;
    // One tar per binary, and that tar holds only "$BIN" (one member).
    let tar_lines: Vec<&str> = pack.lines().filter(|l| l.contains("tar -czf")).collect();
    if tar_lines.len() != 1 {
        return Err(format!(
            "'{PACK_STEP}' must run tar once per binary; found {} tar lines",
            tar_lines.len()
        ));
    }
    // The member list is the tail of the `-C <dir>` line; it must end at "$BIN".
    // The member list is exactly what follows the `-C` dir on that line.
    let members = pack
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("-C \"target/${TARGET}/release\""))
        .and_then(|l| l.strip_prefix("-C \"target/${TARGET}/release\""))
        .map(|rest| rest.trim().trim_end_matches('\\').trim())
        .unwrap_or("");
    if !pack.contains("for BIN in ${{ steps.bins.outputs.names }}")
        || !pack.contains("ARCHIVE=\"${BIN}-${VERSION}-${TARGET}.tar.gz\"")
        || members != "\"$BIN\""
    {
        return Err(format!(
            "'{PACK_STEP}' must write <bin>-<version>-<target>.tar.gz holding only \"$BIN\""
        ));
    }

    let digest = step_run(&wf, "checksums", DIGEST_STEP)
        .ok_or_else(|| format!("checksums has no step named '{DIGEST_STEP}'"))?;
    const SIDECAR_LOOP: &str = "for f in *.tar.gz; do sha256sum \"$f\" > \"$f.sha256\"; done";
    let loop_at = digest.lines().position(|l| l.contains(SIDECAR_LOOP));
    // An `exit` before the loop would make the loop dead text.
    let exit_at = digest
        .lines()
        .position(|l| l.trim_start().starts_with("exit"));
    let loop_runs = match (loop_at, exit_at) {
        (Some(_), None) => true,
        (Some(l), Some(e)) => l < e,
        (None, _) => false,
    };
    if !loop_runs {
        return Err(format!(
            "'{DIGEST_STEP}' must write a .sha256 sidecar beside every *.tar.gz, and reach that loop before any exit"
        ));
    }

    let upload = step_run(&wf, "checksums", UPLOAD_STEP)
        .ok_or_else(|| format!("checksums has no step named '{UPLOAD_STEP}'"))?;
    if !upload.contains("*.tar.gz.sha256") {
        return Err(format!(
            "'{UPLOAD_STEP}' must upload the *.tar.gz.sha256 sidecars"
        ));
    }
    Ok(())
}

fn release_yml() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/release.yml");
    std::fs::read_to_string(path).expect("read release.yml")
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
    assert_ne!(text, mutated, "mutation must change the workflow text");
    let err = check_archive_contract(&mutated)
        .expect_err("workflow without the .sha256 sidecar step must fail the contract");
    assert!(err.contains("sidecar"), "unexpected failure: {err}");
}

#[test]
fn archive_contract_fails_when_pack_step_adds_a_second_binary() {
    let text = release_yml();
    let mutated = text.replace(
        "-C \"target/${TARGET}/release\" \"$BIN\"",
        "-C \"target/${TARGET}/release\" \"$BIN\" extra",
    );
    assert_ne!(text, mutated, "mutation must change the workflow text");
    assert!(check_archive_contract(&mutated).is_err());
}

#[test]
fn archive_contract_fails_when_member_is_placed_before_bin() {
    let text = release_yml();
    let mutated = text.replace(
        "-C \"target/${TARGET}/release\" \"$BIN\"",
        "-C \"target/${TARGET}/release\" \"deps.json\" \"$BIN\"",
    );
    assert_ne!(text, mutated, "mutation must change the workflow text");
    assert!(check_archive_contract(&mutated).is_err());
}

#[test]
fn archive_contract_fails_when_exit_precedes_sidecar_loop() {
    let text = release_yml();
    let mutated = text.replace(
        "for f in *.tar.gz; do sha256sum \"$f\" > \"$f.sha256\"; done",
        "exit 0\n          for f in *.tar.gz; do sha256sum \"$f\" > \"$f.sha256\"; done",
    );
    assert_ne!(text, mutated, "mutation must change the workflow text");
    let err = check_archive_contract(&mutated)
        .expect_err("exit before the sidecar loop must fail the contract");
    assert!(err.contains("sidecar"), "unexpected failure: {err}");
}
