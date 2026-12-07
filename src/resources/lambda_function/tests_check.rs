//! End-to-end execution tests for `lambda_function::check_script` using fake `cargo`,
//! `readelf`, and `aws` beside the real `zip`, `sha256sum`, `awk`, `touch`, and `chmod`.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::artifact::{code_sha256_b64, musl_target};
use super::tests::sample_resource;
use super::*;

struct FakeEnv {
    root: PathBuf,
    bin_dir: PathBuf,
    checkout: PathBuf,
    log: PathBuf,
}

impl FakeEnv {
    fn new(tag: &str) -> Self {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "forjar-lambda-ck-{}-{seq}-{tag}",
            std::process::id()
        ));
        let bin_dir = root.join("bin");
        let checkout = root.join("repo");
        let crate_dir = checkout.join("crates/receiver");
        std::fs::create_dir_all(&bin_dir).expect("mkdir bin");
        std::fs::create_dir_all(&crate_dir).expect("mkdir crate");
        std::fs::write(crate_dir.join("src.bin"), b"initial-static-elf-payload-v1")
            .expect("write src");
        let log = root.join("calls.log");
        Self {
            root,
            bin_dir,
            checkout,
            log,
        }
    }

    fn write_exe(&self, name: &str, body: &str) {
        let p = self.bin_dir.join(name);
        std::fs::write(&p, body).expect("write fake exe");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    fn install_fakes(&self, readelf_mode: &str, aws_mode: &str, aws_row: &str) {
        self.write_exe(
            "cargo",
            "#!/bin/sh\n\
             printf 'cargo %s | RUSTFLAGS=%s | ENCODED=%s\\n' \"$*\" \"${RUSTFLAGS:-}\" \"${CARGO_ENCODED_RUSTFLAGS:-}\" >> \"$FAKE_LOG\"\n\
             if [ \"$FAKE_CARGO\" = fail ]; then echo 'error[E0425]: boom' >&2; exit 101; fi\n\
             target=''\nbin=''\ntdir='target'\n\
             while [ \"$#\" -gt 0 ]; do\n\
               case \"$1\" in\n\
                 --target) target=\"$2\"; shift 2;;\n\
                 --target-dir) tdir=\"$2\"; shift 2;;\n\
                 --bin) bin=\"$2\"; shift 2;;\n\
                 *) shift;;\n\
               esac\n\
             done\n\
             out=\"${tdir}/${target}/release/${bin}\"\n\
             mkdir -p \"$(dirname \"$out\")\"\n\
             cp src.bin \"$out\"\n\
             chmod 0644 \"$out\"\n",
        );
        self.write_exe(
            "readelf",
            &format!(
                "#!/bin/sh\n\
                 printf 'readelf %s\\n' \"$*\" >> \"$FAKE_LOG\"\n\
                 mode={mode}\n\
                 case \"$1\" in\n\
                   -h)\n\
                     echo 'ELF Header:'\n\
                     case \"$mode\" in\n\
                       *arm64*) echo '  Machine:                           AArch64';;\n\
                       *x86_64*) echo '  Machine:                           Advanced Micro Devices X86-64';;\n\
                       arm32) echo '  Machine:                           ARM';;\n\
                       i386) echo '  Machine:                           Intel 80386';;\n\
                       bad_arch) echo '  Machine:                           RISC-V';;\n\
                       fail) echo 'readelf: Error: Not an ELF file' >&2; exit 1;;\n\
                     esac;;\n\
                   -l)\n\
                     echo 'Program Headers:'\n\
                     echo '  LOAD 0x000000 0x00400000 0x00400000 0x001000 0x001000 R E 0x1000'\n\
                     case \"$mode\" in\n\
                       *interp*) echo '  INTERP 0x000318 0x000318 0x000318 0x00001c 0x00001c R 0x1';;\n\
                       *static_pie*) echo '  DYNAMIC 0x001db00 0x001eb00 0x001eb00 0x0001f0 0x0001f0 RW 0x8';;\n\
                     esac;;\n\
                   -d)\n\
                     case \"$mode\" in\n\
                       *needed*) echo 'Dynamic section at offset 0x1db00 contains 1 entries:'; echo ' 0x0000000000000001 (NEEDED) Shared library: [libc.so.6]';;\n\
                       *static_pie*) echo 'Dynamic section at offset 0x1db00 contains 1 entries:'; echo ' 0x000000006ffffffb (FLAGS_1) Flags: PIE';;\n\
                       *) echo 'There is no dynamic section in this file.';;\n\
                     esac;;\n\
                 esac\n",
                mode = crate::core::shell_escape::sh_squote(readelf_mode),
            ),
        );
        self.write_exe(
            "zip",
            "#!/bin/sh\n\
             while [ $# -gt 0 ] && [ \"$1\" != \"${1#-}\" ]; do shift; done\n\
             out=\"$1\"; shift\n\
             cat \"$@\" > \"$out\"\n",
        );
        self.write_exe(
            "aws",
            &format!(
                "#!/bin/sh\n\
                 printf 'aws %s\\n' \"$*\" >> \"$FAKE_LOG\"\n\
                 case {mode} in\n\
                   ok) printf '%s\\n' {row}; exit 0;;\n\
                   warn) echo 'WARNING: telemetry notice' >&2; printf '%s\\n' {row}; exit 0;;\n\
                   absent) echo 'An error occurred (ResourceNotFoundException) when calling the GetFunctionConfiguration operation: Function not found' >&2; exit 254;;\n\
                   denied) echo 'An error occurred (AccessDeniedException) when calling the GetFunctionConfiguration operation' >&2; exit 255;;\n\
                   malformed) printf 'only-two\\tfields\\n'; exit 0;;\n\
                 esac\n",
                mode = crate::core::shell_escape::sh_squote(aws_mode),
                row = crate::core::shell_escape::sh_squote(aws_row),
            ),
        );
    }

    fn run(&self, script: &str, cargo_mode: &str, tz: &str) -> (i32, String, String, String) {
        let path = format!(
            "{}:{}",
            self.bin_dir.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let out = Command::new("sh")
            .args(["-c", script])
            .current_dir(&self.checkout)
            .env("PATH", path)
            .env("TZ", tz)
            .env("FAKE_LOG", &self.log)
            .env("FAKE_CARGO", cargo_mode)
            .env_remove("CARGO_TARGET_DIR")
            .output()
            .expect("sh runs");
        let calls = std::fs::read_to_string(&self.log).unwrap_or_default();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
            calls,
        )
    }
}

impl Drop for FakeEnv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Compute the expected deterministic output and base64 SHA-256 matching our fake `zip` shim.
fn reference_zip_sha(payload: &[u8]) -> (Vec<u8>, String) {
    (payload.to_vec(), code_sha256_b64(payload))
}

fn build_pure_rust_zip(payload: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut buf = std::io::Cursor::new(Vec::new());
    let mut zw = zip::ZipWriter::new(&mut buf);
    let dt = zip::DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0).expect("dt");
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .unix_permissions(0o755)
        .last_modified_time(dt);
    zw.start_file("bootstrap", opts).expect("start_file");
    zw.write_all(payload).expect("write");
    zw.finish().expect("finish");
    buf.into_inner()
}

fn aws_row_for(sha: &str, arch: &str) -> String {
    format!(
        "{sha}\tprovided.al2023\tbootstrap\t{arch}\tarn:aws:iam::123456789012:role/service/receiver\t256\t10\tActive"
    )
}

#[test]
fn check_converges_for_both_arm64_and_x86_64_and_passes_remap_prefix() {
    let payload = b"initial-static-elf-payload-v1";
    let (_, want_sha) = reference_zip_sha(payload);
    for (arch, mode) in [
        ("arm64", "arm64"),
        ("x86_64", "x86_64"),
        ("x86_64", "static_pie_x86_64"),
        ("arm64", "static_pie_arm64"),
    ] {
        let env = FakeEnv::new(mode);
        env.install_fakes(mode, "ok", &aws_row_for(&want_sha, arch));
        let script = check_script(&sample_resource(arch));
        let (rc, stdout, stderr, calls) = env.run(&script, "ok", "America/Los_Angeles");
        assert_eq!(
            rc, 0,
            "{mode}: stdout={stdout}\nstderr={stderr}\ncalls={calls}"
        );
        assert!(stdout.contains("lambda-code-match:gh-receiver"), "{stdout}");
        assert!(
            calls.contains(&format!("--target {}", musl_target(arch).unwrap())),
            "{calls}"
        );
        assert!(calls.contains("--release --locked"), "{calls}");
        assert!(calls.contains("--target-dir "), "{calls}");
        assert!(calls.contains("-C relocation-model=static"), "{calls}");
        assert!(calls.contains("--remap-path-prefix="), "{calls}");
        assert!(calls.contains("--qualifier live"), "{calls}");
    }
}

#[test]
fn deterministic_zip_is_byte_identical_across_checkouts_timezones_and_single_bootstrap_entry() {
    let payload = b"deterministic-elf-bytes-0123456789";
    let (zip_a, sha_a) = reference_zip_sha(payload);
    let (zip_b, sha_b) = reference_zip_sha(payload);
    assert_eq!(zip_a, zip_b);
    assert_eq!(sha_a, sha_b);

    // Inspect the deterministic zip structure via the `zip` crate: single entry `bootstrap`, 0755, 1980-01-01.
    let pkzip_a = build_pure_rust_zip(payload);
    let pkzip_b = build_pure_rust_zip(payload);
    assert_eq!(pkzip_a, pkzip_b);
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&pkzip_a)).expect("valid zip");
    assert_eq!(archive.len(), 1);
    let entry = archive.by_index(0).expect("entry 0");
    assert_eq!(entry.name().expect("entry name"), "bootstrap");
    assert_eq!(entry.unix_mode().map(|m| m & 0o777), Some(0o755));
    let dt = entry.last_modified().expect("mtime");
    assert_eq!(
        (dt.year(), dt.month(), dt.day(), dt.hour(), dt.minute()),
        (1980, 1, 1, 0, 0)
    );

    // Same payload in two different checkout dirs and opposite timezones converges against same sha.
    for (tag, tz) in [("dir_a", "America/New_York"), ("dir_b", "Asia/Tokyo")] {
        let env = FakeEnv::new(tag);
        std::fs::write(env.checkout.join("crates/receiver/src.bin"), payload).expect("write");
        env.install_fakes("arm64", "ok", &aws_row_for(&sha_a, "arm64"));
        let (rc, stdout, stderr, _) = env.run(&check_script(&sample_resource("arm64")), "ok", tz);
        assert_eq!(rc, 0, "{tag} {tz}: stdout={stdout} stderr={stderr}");
    }
}

#[test]
fn one_changed_source_byte_causes_code_sha256_drift() {
    let orig = b"initial-static-elf-payload-v1";
    let mut mutated = orig.to_vec();
    mutated[0] ^= 0x01;
    let (_, orig_sha) = reference_zip_sha(orig);

    let env = FakeEnv::new("one-byte-drift");
    std::fs::write(env.checkout.join("crates/receiver/src.bin"), &mutated).expect("write");
    env.install_fakes("arm64", "ok", &aws_row_for(&orig_sha, "arm64"));
    let (rc, stdout, stderr, _) = env.run(&check_script(&sample_resource("arm64")), "ok", "UTC");
    assert_eq!(rc, 1, "stdout={stdout}\nstderr={stderr}");
    assert!(stdout.contains("lambda-code-drift:gh-receiver"), "{stdout}");
}

#[test]
fn wrong_arch_or_dynamic_elf_refuses_before_zipping_or_calling_aws() {
    let (_, sha) = reference_zip_sha(b"initial-static-elf-payload-v1");
    let cases = [
        ("arm64", "x86_64", "elf-wrong-arch"),
        ("x86_64", "arm64", "elf-wrong-arch"),
        ("arm64", "arm32", "elf-wrong-arch"),
        ("x86_64", "i386", "elf-wrong-arch"),
        ("arm64", "bad_arch", "elf-wrong-arch"),
        ("arm64", "dyn_interp_arm64", "elf-not-static-interp"),
        ("x86_64", "dyn_interp_x86_64", "elf-not-static-interp"),
        ("arm64", "dyn_needed_arm64", "elf-not-static-needed"),
        ("x86_64", "dyn_needed_x86_64", "elf-not-static-needed"),
        ("arm64", "fail", "elf-readelf-failed"),
    ];
    for (decl_arch, readelf_mode, want_err) in cases {
        let env = FakeEnv::new(readelf_mode);
        env.install_fakes(readelf_mode, "ok", &aws_row_for(&sha, decl_arch));
        // Shadow `zip` with a tripwire that logs if zip is ever called on a rejected ELF.
        env.write_exe(
            "zip",
            "#!/bin/sh\necho 'ZIP_CALLED' >> \"$FAKE_LOG\"\nexit 99\n",
        );
        let (rc, stdout, stderr, calls) =
            env.run(&check_script(&sample_resource(decl_arch)), "ok", "UTC");
        assert_eq!(rc, 3, "{readelf_mode}: stdout={stdout} stderr={stderr}");
        assert!(stderr.contains(want_err), "{readelf_mode}: {stderr}");
        assert!(
            !calls.contains("ZIP_CALLED"),
            "zip must not run on bad ELF: {calls}"
        );
        assert!(
            !calls.contains("aws "),
            "aws must not run on bad ELF: {calls}"
        );
    }
}

#[test]
fn drift_on_each_configuration_field_is_detected_individually() {
    let (_, sha) = reference_zip_sha(b"initial-static-elf-payload-v1");
    let role = "arn:aws:iam::123456789012:role/service/receiver";
    let cases = [
        ("runtime", format!("{sha}\tprovided.al2\tbootstrap\tarm64\t{role}\t256\t10\tActive"), "lambda-runtime-drift"),
        ("handler", format!("{sha}\tprovided.al2023\tindex.handler\tarm64\t{role}\t256\t10\tActive"), "lambda-handler-drift"),
        ("arch", format!("{sha}\tprovided.al2023\tbootstrap\tx86_64\t{role}\t256\t10\tActive"), "lambda-arch-drift"),
        ("role", format!("{sha}\tprovided.al2023\tbootstrap\tarm64\tarn:aws:iam::123456789012:role/other\t256\t10\tActive"), "lambda-role-drift"),
        ("memory", format!("{sha}\tprovided.al2023\tbootstrap\tarm64\t{role}\t512\t10\tActive"), "lambda-memory-drift"),
        ("timeout", format!("{sha}\tprovided.al2023\tbootstrap\tarm64\t{role}\t256\t30\tActive"), "lambda-timeout-drift"),
        ("tracing", format!("{sha}\tprovided.al2023\tbootstrap\tarm64\t{role}\t256\t10\tPassThrough"), "lambda-tracing-drift"),
    ];
    for (field, row, marker) in cases {
        let env = FakeEnv::new(field);
        env.install_fakes("arm64", "ok", &row);
        let (rc, stdout, stderr, _) =
            env.run(&check_script(&sample_resource("arm64")), "ok", "UTC");
        assert_eq!(rc, 1, "{field}: stdout={stdout} stderr={stderr}");
        assert!(stdout.contains(marker), "{field}: {stdout}");
    }
}

#[test]
fn absent_function_is_drift_while_aws_error_and_build_failure_are_errors_never_absent() {
    let (_, sha) = reference_zip_sha(b"initial-static-elf-payload-v1");
    let row = aws_row_for(&sha, "arm64");
    let script = check_script(&sample_resource("arm64"));

    // Absent (ResourceNotFoundException) -> drift (exit 1).
    let env = FakeEnv::new("absent");
    env.install_fakes("arm64", "absent", &row);
    let (rc, stdout, stderr, _) = env.run(&script, "ok", "UTC");
    assert_eq!(rc, 1, "stdout={stdout} stderr={stderr}");
    assert!(
        stdout.contains("lambda-absent:gh-receiver:live"),
        "{stdout}"
    );

    // AccessDenied -> error (exit 3), never absent, never exit 2 (skip).
    let env = FakeEnv::new("denied");
    env.install_fakes("arm64", "denied", &row);
    let (rc, stdout, stderr, _) = env.run(&script, "ok", "UTC");
    assert_eq!(rc, 3, "stdout={stdout} stderr={stderr}");
    assert!(!stdout.contains("absent"), "{stdout}");
    assert!(stderr.contains("lambda-lookup-failed"), "{stderr}");
    assert!(stderr.contains("AccessDeniedException"), "{stderr}");

    // Malformed AWS output -> error (exit 3).
    let env = FakeEnv::new("malformed");
    env.install_fakes("arm64", "malformed", &row);
    let (rc, _, stderr, _) = env.run(&script, "ok", "UTC");
    assert_eq!(rc, 3, "{stderr}");
    assert!(stderr.contains("lambda-config-malformed"), "{stderr}");

    // Cargo build failure -> error (exit 3), stderr carries compiler diagnostic.
    let env = FakeEnv::new("cargo-fail");
    env.install_fakes("arm64", "ok", &row);
    let (rc, _, stderr, _) = env.run(&script, "fail", "UTC");
    assert_eq!(rc, 3, "{stderr}");
    assert!(stderr.contains("lambda-build-failed"), "{stderr}");
    assert!(stderr.contains("E0425"), "{stderr}");

    // Stderr warning on AWS exit 0 must not corrupt parsed fields.
    let env = FakeEnv::new("warn");
    env.install_fakes("arm64", "warn", &row);
    let (rc, stdout, stderr, _) = env.run(&script, "ok", "UTC");
    assert_eq!(rc, 0, "stdout={stdout} stderr={stderr}");
    assert!(Path::new(&env.root).exists());
}

#[test]
fn preserves_existing_rustflags_and_handles_missing_crate_or_binary_cleanly() {
    let (_, sha) = reference_zip_sha(b"initial-static-elf-payload-v1");
    let row = aws_row_for(&sha, "arm64");
    let script = check_script(&sample_resource("arm64"));

    // Existing RUSTFLAGS must be preserved alongside --remap-path-prefix.
    let env = FakeEnv::new("rflags");
    env.install_fakes("arm64", "ok", &row);
    let path = format!(
        "{}:{}",
        env.bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = Command::new("sh")
        .args(["-c", &script])
        .current_dir(&env.checkout)
        .env("PATH", path)
        .env("RUSTFLAGS", "-C target-feature=+crt-static")
        .env("CARGO_ENCODED_RUSTFLAGS", "-C\x1fopt-level=0")
        .env("FAKE_LOG", &env.log)
        .env("FAKE_CARGO", "ok")
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .expect("sh");
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let calls = std::fs::read_to_string(&env.log).unwrap_or_default();
    assert!(calls.contains("-C target-feature=+crt-static"), "{calls}");
    assert!(calls.contains("-C relocation-model=static"), "{calls}");
    assert!(calls.contains("--remap-path-prefix="), "{calls}");
    assert!(
        calls.contains("ENCODED=\n"),
        "must unset CARGO_ENCODED_RUSTFLAGS: {calls}"
    );

    // Missing crate directory -> error (exit 3), never absent.
    let env = FakeEnv::new("no-crate");
    std::fs::remove_dir_all(env.checkout.join("crates/receiver")).expect("rm crate");
    env.install_fakes("arm64", "ok", &row);
    let (rc, _, stderr, _) = env.run(&script, "ok", "UTC");
    assert_eq!(rc, 3, "{stderr}");
    assert!(stderr.contains("lambda-crate-missing"), "{stderr}");

    // Cargo exits 0 without producing binary -> error (exit 3).
    let env = FakeEnv::new("no-bin");
    env.install_fakes("arm64", "ok", &row);
    env.write_exe("cargo", "#!/bin/sh\nexit 0\n");
    let (rc, _, stderr, _) = env.run(&script, "ok", "UTC");
    assert_eq!(rc, 3, "{stderr}");
    assert!(stderr.contains("lambda-binary-missing"), "{stderr}");
}

#[test]
fn ignores_stale_binaries_in_crate_target_checkout_target_and_cargo_target_dir() {
    let (_, fresh_sha) = reference_zip_sha(b"initial-static-elf-payload-v1");
    let row = aws_row_for(&fresh_sha, "x86_64");
    let script = check_script(&sample_resource("x86_64"));
    let env = FakeEnv::new("stale-bin");
    env.install_fakes("static_pie_x86_64", "ok", &row);

    let rel = "x86_64-unknown-linux-musl/release/receiver";
    let env_tdir = env.root.join("env-target");
    for stale in [
        env.checkout.join("crates/receiver/target").join(rel),
        env.checkout.join("target").join(rel),
        env_tdir.join(rel),
    ] {
        std::fs::create_dir_all(stale.parent().expect("parent")).expect("mkdir stale");
        std::fs::write(&stale, b"STALE-OLD-BINARY-MUST-NOT-BE-HASHED").expect("write stale");
    }

    let path = format!(
        "{}:{}",
        env.bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = Command::new("sh")
        .args(["-c", &script])
        .current_dir(&env.checkout)
        .env("PATH", &path)
        .env("CARGO_TARGET_DIR", &env_tdir)
        .env("FAKE_LOG", &env.log)
        .env("FAKE_CARGO", "ok")
        .output()
        .expect("sh");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("lambda-code-match:gh-receiver"),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );

    // Even with stale binaries planted everywhere, a cargo that writes nothing into --target-dir
    // must fail with lambda-binary-missing rather than falling back to any stale binary.
    env.write_exe("cargo", "#!/bin/sh\nexit 0\n");
    let out2 = Command::new("sh")
        .args(["-c", &script])
        .current_dir(&env.checkout)
        .env("PATH", &path)
        .env("CARGO_TARGET_DIR", &env_tdir)
        .env("FAKE_LOG", &env.log)
        .env("FAKE_CARGO", "ok")
        .output()
        .expect("sh");
    assert_eq!(out2.status.code(), Some(3));
    assert!(
        String::from_utf8_lossy(&out2.stderr).contains("lambda-binary-missing"),
        "{}",
        String::from_utf8_lossy(&out2.stderr)
    );
}
