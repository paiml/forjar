//! Unit and post-resolution validation tests for `lambda_function` (W08b #1659).

use super::artifact::{
    build_and_package_snippet, code_sha256_b64, elf_machine_regex, musl_target, FIXED_MTIME_TOUCH,
    PRELUDE_HELPERS,
};
use super::*;
use crate::core::codegen;
use crate::core::parser::{parse_config, validate_config};
use crate::core::resolver::resolve_resource_templates;
use crate::core::types::{LambdaSpec, Resource, ResourceType};

pub(super) fn sample_resource(arch: &str) -> Resource {
    Resource {
        resource_type: ResourceType::LambdaFunction,
        lambda: LambdaSpec {
            lambda_function: Some("gh-receiver".into()),
            lambda_region: Some("us-east-1".into()),
            lambda_arch: Some(arch.into()),
            lambda_crate: Some("crates/receiver".into()),
            lambda_bin: Some("receiver".into()),
            lambda_role: Some("arn:aws:iam::123456789012:role/service/receiver".into()),
            lambda_memory: Some(256),
            lambda_timeout: Some(10),
            lambda_alias: Some("live".into()),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn spec_of_applies_defaults_and_preserves_fields() {
    let mut r = sample_resource("arm64");
    r.lambda.lambda_memory = None;
    r.lambda.lambda_timeout = None;
    r.lambda.lambda_alias = None;
    let s = spec_of(&r).expect("valid");
    assert_eq!(s.memory, 128);
    assert_eq!(s.timeout, 30);
    assert_eq!(s.alias, "live");
    assert_eq!(s.arch, "arm64");
}

#[test]
fn spec_of_refuses_unsupported_state() {
    for bad_state in ["stopped", "disabled"] {
        let mut r = sample_resource("arm64");
        r.state = Some(bad_state.into());
        let err = spec_of(&r).unwrap_err().to_string();
        assert!(err.contains(bad_state), "{err}");
    }
    let mut r = sample_resource("arm64");
    r.state = Some("present".into());
    assert!(!spec_of(&r).expect("present").absent);

    r.state = Some("absent".into());
    assert!(spec_of(&r).expect("absent").absent);
}

#[test]
fn musl_target_and_elf_regex_cover_only_closed_arch_set() {
    assert_eq!(musl_target("x86_64"), Some("x86_64-unknown-linux-musl"));
    assert_eq!(musl_target("arm64"), Some("aarch64-unknown-linux-musl"));
    assert_eq!(musl_target("riscv64"), None);
    assert!(elf_machine_regex("x86_64").is_some());
    assert!(elf_machine_regex("arm64").is_some());
    assert!(elf_machine_regex("mips").is_none());
}

#[test]
fn code_sha256_b64_matches_known_sha256_vector() {
    // SHA-256("") in standard base64 is the canonical empty-input test vector.
    assert_eq!(
        code_sha256_b64(b""),
        "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU="
    );
    assert_eq!(
        code_sha256_b64(b"hello"),
        "LPJNul+wow4m6DsqxbninhsWHlwfp0JecwQzYpOLmCQ="
    );
}

#[test]
fn check_script_embeds_build_remap_elf_zip_and_aws_commands() {
    let s = check_script(&sample_resource("x86_64"));
    assert!(
        s.contains(
            "cargo build --release --locked --target 'x86_64-unknown-linux-musl' --target-dir \"$tdir\" --bin 'receiver'"
        ),
        "{s}"
    );
    assert!(s.contains("-C relocation-model=static"), "{s}");
    assert!(s.contains("unset CARGO_ENCODED_RUSTFLAGS"), "{s}");
    assert!(s.contains("--remap-path-prefix="), "{s}");
    assert!(
        s.contains("--remap-path-prefix=${work}=/forjar-build"),
        "{s}"
    );
    let snippet = build_and_package_snippet(&spec_of(&sample_resource("x86_64")).expect("valid"));
    assert!(
        snippet.contains("--remap-path-prefix=${work}=/forjar-build"),
        "{snippet}"
    );
    assert!(s.contains("readelf -h"), "{s}");
    assert!(s.contains("readelf -l"), "{s}");
    assert!(s.contains("readelf -d"), "{s}");
    assert!(s.contains("chmod 0755"), "{s}");
    assert!(s.contains(&format!("touch -t {FIXED_MTIME_TOUCH}")), "{s}");
    assert!(s.contains("zip -q -X -D"), "{s}");
    assert!(
        s.contains("aws lambda get-function-configuration --function-name 'gh-receiver' --qualifier 'live' --region 'us-east-1'"),
        "{s}"
    );
}

#[test]
fn resolved_template_bypass_is_blocked_at_resolution_and_codegen() {
    // Parse-time stand-ins accept `{{params.dir}}` and `{{params.arch}}`; resolution must
    // re-validate so malicious resolved values never reach shell codegen.
    let cases = [
        (
            "dir: '../outside'",
            "lambda_crate: '{{params.dir}}'",
            "lambda_crate",
        ),
        (
            "dir: 'crates/a;id'",
            "lambda_crate: '{{params.dir}}'",
            "lambda_crate",
        ),
        (
            "dir: '--manifest-path'",
            "lambda_crate: '{{params.dir}}'",
            "lambda_crate",
        ),
        (
            "arch: 'riscv64'",
            "lambda_arch: '{{params.arch}}'",
            "lambda_arch",
        ),
        (
            "role: 'arn:aws:iam::123456789012:user/x'",
            "lambda_role: '{{params.role}}'",
            "lambda_role",
        ),
        (
            "fn_name: 'bad;name'",
            "lambda_function: '{{params.fn_name}}'",
            "lambda_function",
        ),
    ];
    for (param_entry, override_field, field_name) in cases {
        let mut yaml = format!(
            "version: \"1.0\"\nname: t\nparams: {{{param_entry}}}\n\
             machines: {{m: {{hostname: m, addr: 127.0.0.1}}}}\n\
             resources:\n  fn:\n    type: lambda_function\n    machine: m\n"
        );
        for (k, v) in [
            ("lambda_function", "gh-receiver"),
            ("lambda_region", "us-east-1"),
            ("lambda_arch", "arm64"),
            ("lambda_crate", "crates/receiver"),
            ("lambda_bin", "receiver"),
            ("lambda_role", "arn:aws:iam::123456789012:role/receiver"),
        ] {
            if !override_field.starts_with(k) {
                yaml.push_str(&format!("    {k}: \"{v}\"\n"));
            }
        }
        yaml.push_str(&format!("    {override_field}\n"));

        let cfg = parse_config(&yaml).expect("parses");
        assert!(
            validate_config(&cfg).is_empty(),
            "parse-time stand-in should accept {override_field}"
        );
        let res_err = resolve_resource_templates(&cfg.resources["fn"], &cfg.params, &cfg.machines)
            .expect_err("post-resolution validation must reject bad resolved value");
        assert!(res_err.contains(field_name), "{res_err}");

        // Even if an attacker mutates a Resource directly past resolution, codegen refuses it.
        let mut direct = sample_resource("arm64");
        direct.lambda.lambda_crate = Some("../escape; touch /tmp/pwn".into());
        for script in [
            check_script(&direct),
            state_query_script(&direct),
            apply_script(&direct),
        ] {
            assert!(script.starts_with("echo 'REFUSED:"), "{script}");
            assert!(script.ends_with("exit 3"), "{script}");
            assert!(!script.contains("cargo build"), "{script}");
            assert!(!script.contains("aws lambda"), "{script}");
        }
    }
}

#[cfg(unix)]
#[test]
fn apply_script_routes_valid_specs_and_refuses_invalid_specs() {
    let valid = sample_resource("arm64");
    let script = codegen::apply_script(&valid).expect("routed");
    assert!(script.contains("aws lambda create-function"), "{script}");
    assert!(script.contains("aws lambda update-alias"), "{script}");
    assert!(script.contains("lambda-published-sha-mismatch"), "{script}");

    let invalid = Resource {
        resource_type: ResourceType::LambdaFunction,
        ..Default::default()
    };
    let script = codegen::apply_script(&invalid).expect("routed");
    let out = std::process::Command::new("sh")
        .args(["-c", &script])
        .output()
        .expect("sh runs");
    assert_eq!(out.status.code(), Some(3), "{script}");
    assert!(out.stdout.is_empty(), "{script}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("REFUSED:"), "{err}");
}

#[cfg(unix)]
#[test]
fn build_remaps_work_target_dir_for_deterministic_code_sha256() {
    use std::os::unix::fs::PermissionsExt;

    let root = std::env::temp_dir().join(format!("forjar-lambda-remap-{}", std::process::id()));
    let bin_dir = root.join("bin");
    let checkout = root.join("repo");
    let tdirs_log = root.join("tdirs.log");
    std::fs::create_dir_all(&bin_dir).expect("mkdir bin");
    std::fs::create_dir_all(checkout.join("crates/receiver")).expect("mkdir crate");

    let write_exe = |name: &str, body: &str| {
        let p = bin_dir.join(name);
        std::fs::write(&p, body).expect("write exe");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    };

    // Fake cargo embeds `--target-dir` into the built binary UNLESS
    // `--remap-path-prefix=<work>=/forjar-build` is present in RUSTFLAGS.
    write_exe(
        "cargo",
        "#!/bin/sh\n\
         target=''\nbin=''\ntdir='target'\n\
         while [ \"$#\" -gt 0 ]; do\n\
           case \"$1\" in\n\
             --target) target=\"$2\"; shift 2;;\n\
             --target-dir) tdir=\"$2\"; shift 2;;\n\
             --bin) bin=\"$2\"; shift 2;;\n\
             *) shift;;\n\
           esac\n\
         done\n\
         printf '%s\\n' \"$tdir\" >> \"$FAKE_TDIRS\"\n\
         work_dir=\"${tdir%/target}\"\n\
         out=\"${tdir}/${target}/release/${bin}\"\n\
         mkdir -p \"$(dirname \"$out\")\"\n\
         case \" ${RUSTFLAGS:-} \" in\n\
           *\" --remap-path-prefix=${work_dir}=/forjar-build \"*)\n\
             printf 'elf:/forjar-build/target\\n' > \"$out\";;\n\
           *)\n\
             printf 'elf:%s\\n' \"$tdir\" > \"$out\";;\n\
         esac\n\
         chmod 0644 \"$out\"\n",
    );
    write_exe(
        "readelf",
        "#!/bin/sh\n\
         case \"$1\" in\n\
           -h) echo '  Machine:                           AArch64';;\n\
           -l) echo '  LOAD 0x0 0x0 0x0 0x1 0x1 R E 0x1000';;\n\
           -d) echo 'There is no dynamic section in this file.';;\n\
         esac\n",
    );
    write_exe(
        "zip",
        "#!/bin/sh\n\
         while [ $# -gt 0 ] && [ \"$1\" != \"${1#-}\" ]; do shift; done\n\
         out=\"$1\"; shift\n\
         cat \"$@\" > \"$out\"\n",
    );

    let spec = spec_of(&sample_resource("arm64")).expect("valid");
    let script = format!(
        "{PRELUDE_HELPERS}{}printf '%s\\n' \"$local_sha\"\n",
        build_and_package_snippet(&spec),
    );
    let path_env = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let run_once = || {
        let out = std::process::Command::new("sh")
            .args(["-c", &script])
            .current_dir(&checkout)
            .env("PATH", &path_env)
            .env("FAKE_TDIRS", &tdirs_log)
            .output()
            .expect("sh runs");
        assert!(
            out.status.success(),
            "build failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    let sha1 = run_once();
    let sha2 = run_once();
    let tdirs = std::fs::read_to_string(&tdirs_log).expect("read tdirs");
    let lines: Vec<&str> = tdirs.lines().collect();
    let _ = std::fs::remove_dir_all(&root);

    assert_eq!(lines.len(), 2, "expected two runs: {tdirs}");
    assert_ne!(lines[0], lines[1], "each run must use a distinct mktemp -d");
    assert_eq!(sha1.len(), 44, "base64 SHA-256 must be 44 chars: {sha1}");
    assert_eq!(
        sha1, sha2,
        "CodeSha256 must match across distinct $work dirs"
    );
}
