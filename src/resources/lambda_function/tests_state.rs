//! End-to-end execution tests for `lambda_function::state_query_script` with fake `aws`.

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use super::tests::sample_resource;
use super::*;
use crate::core::shell_escape::sh_squote;

fn run_state_query(r: &Resource, aws_mode: &str, row: &str) -> (i32, String, String, String) {
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "forjar-lambda-sq-{}-{seq}-{aws_mode}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let log = dir.join("calls.log");
    let aws = dir.join("aws");
    std::fs::write(
        &aws,
        format!(
            "#!/bin/sh\n\
             printf 'aws %s\\n' \"$*\" >> \"$FAKE_LOG\"\n\
             case {mode} in\n\
               ok) printf '%s\\n' {row}; exit 0;;\n\
               warn) echo 'WARNING: sdk notice' >&2; printf '%s\\n' {row}; exit 0;;\n\
               absent) echo 'An error occurred (ResourceNotFoundException) when calling the GetFunctionConfiguration operation' >&2; exit 254;;\n\
               denied) echo 'An error occurred (AccessDeniedException) when calling the GetFunctionConfiguration operation' >&2; exit 255;;\n\
               empty) exit 0;;\n\
             esac\n",
            mode = sh_squote(aws_mode),
            row = sh_squote(row),
        ),
    )
    .expect("write aws");
    std::fs::set_permissions(&aws, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    // Tripwire fakes for cargo and readelf: state_query must be read-only AWS observation only.
    for tool in ["cargo", "readelf"] {
        let p = dir.join(tool);
        std::fs::write(
            &p,
            format!("#!/bin/sh\necho '{tool}_CALLED' >> \"$FAKE_LOG\"\nexit 99\n"),
        )
        .expect("write tripwire");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let path = format!(
        "{}:{}",
        dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = Command::new("sh")
        .args(["-c", &state_query_script(r)])
        .env("PATH", path)
        .env("FAKE_LOG", &log)
        .output()
        .expect("sh runs");
    let calls = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        calls,
    )
}

const SAMPLE_ROW: &str = "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=\tprovided.al2023\tbootstrap\tarm64\tarn:aws:iam::123456789012:role/service/receiver\t256\t10\tActive";

#[test]
fn state_query_prints_all_eight_live_fields_and_never_runs_cargo_or_readelf() {
    let r = sample_resource("arm64");
    let (rc, stdout, stderr, calls) = run_state_query(&r, "ok", SAMPLE_ROW);
    assert_eq!(rc, 0, "stderr={stderr}");
    assert_eq!(
        stdout,
        "function=gh-receiver alias=live present=yes code_sha256=47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU= runtime=provided.al2023 handler=bootstrap arch=arm64 role=arn:aws:iam::123456789012:role/service/receiver memory=256 timeout=10 tracing=Active\n"
    );
    assert!(!calls.contains("cargo_CALLED"), "{calls}");
    assert!(!calls.contains("readelf_CALLED"), "{calls}");
}

#[test]
fn state_query_absent_prints_present_no_and_exits_zero() {
    let r = sample_resource("arm64");
    let (rc, stdout, stderr, _) = run_state_query(&r, "absent", "");
    assert_eq!(rc, 0, "stderr={stderr}");
    assert_eq!(stdout, "function=gh-receiver alias=live present=no\n");
}

#[test]
fn state_query_denied_or_malformed_is_an_error_never_absent() {
    let r = sample_resource("arm64");
    for (mode, want_err) in [
        ("denied", "lambda-lookup-failed"),
        ("empty", "lambda-config-malformed"),
    ] {
        let (rc, stdout, stderr, _) = run_state_query(&r, mode, "");
        assert_eq!(rc, 3, "{mode}: stdout={stdout} stderr={stderr}");
        assert!(
            stdout.is_empty(),
            "{mode}: stdout must be empty, got {stdout}"
        );
        assert!(stderr.contains(want_err), "{mode}: {stderr}");
    }
}

#[test]
fn state_query_ignores_stderr_warnings_and_detects_out_of_band_changes() {
    let r = sample_resource("arm64");
    let (rc, a, _, _) = run_state_query(&r, "warn", SAMPLE_ROW);
    assert_eq!(rc, 0);
    assert!(!a.contains("WARNING"), "{a}");

    let changed = SAMPLE_ROW.replace("Active", "PassThrough");
    let (rc, b, _, _) = run_state_query(&r, "ok", &changed);
    assert_eq!(rc, 0);
    assert_ne!(a, b);
}
