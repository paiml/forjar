//! W08b (#1659): `lambda_function` build, static ELF verification, deterministic zip,
//! and base64 SHA-256 (`CodeSha256`) helpers.
//!
//! Shared between `check_script` (W08b) and `apply_script` (W08c #1660) so both phases
//! build, verify, package, and hash the exact same artifact bytes.

use base64::Engine;
use sha2::{Digest, Sha256};

use super::LambdaFunction;
use crate::core::shell_escape::sh_squote;

/// Fixed UTC timestamp (`1980-01-01 00:00:00`) for `touch -t`, the DOS zip epoch.
pub const FIXED_MTIME_TOUCH: &str = "198001010000.00";

/// Map a validated `lambda_arch` to its static musl Rust target triple.
pub fn musl_target(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" => Some("x86_64-unknown-linux-musl"),
        "arm64" => Some("aarch64-unknown-linux-musl"),
        _ => None,
    }
}

/// Extended regex matching the `readelf -h` `Machine:` header line for `arch`.
pub fn elf_machine_regex(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" => Some(
            "^[[:space:]]*Machine:[[:space:]]*(Advanced Micro Devices )?[Xx]86-64[[:space:]]*$",
        ),
        "arm64" => Some("^[[:space:]]*Machine:[[:space:]]*AArch64[[:space:]]*$"),
        _ => None,
    }
}

/// Compute AWS Lambda's `CodeSha256` format: standard base64 of the raw SHA-256 digest.
pub fn code_sha256_b64(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    base64::engine::general_purpose::STANDARD.encode(digest)
}

/// Common shell prelude: locale/UTC pinning, temp workspace with EXIT/signal cleanup,
/// and isolated error/cleanup helpers (never sharing a line with declared values so
/// the I8 line-scoped linter sees only internal mktemp variables).
pub(crate) const PRELUDE_HELPERS: &str = r#"LC_ALL=C; export LC_ALL
TZ=UTC; export TZ
work="$(mktemp -d)" || { echo 'mktemp-failed' >&2; exit 3; }
errf="$work/err"
cleanup() {
  rm -rf "${work:?}"
}
trap cleanup EXIT
trap 'cleanup; exit 130' INT
trap 'cleanup; exit 143' TERM
show_err() {
  cat "$errf" >&2
}
die() {
  echo "$1" >&2
  exit 3
}
"#;

/// Pure POSIX `awk` converter from 64 lowercase hex SHA-256 digits to 44-char base64.
/// Avoids depending on `openssl` or `xxd` and avoids `printf "$var"` (SC2059).
const HEX_TO_B64_HELPER: &str = r#"hex_to_b64() {
  printf '%s\n' "$1" | awk 'BEGIN{
    b="ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
    for(i=0;i<16;i++) h[substr("0123456789abcdef",i+1,1)]=i
  }
  {
    s=tolower($1); out=""
    for(i=1;i<=60;i+=6){
      v=((((h[substr(s,i,1)]*16+h[substr(s,i+1,1)])*16+h[substr(s,i+2,1)])*16+h[substr(s,i+3,1)])*16+h[substr(s,i+4,1)])*16+h[substr(s,i+5,1)]
      c4=v%64; v=int(v/64); c3=v%64; v=int(v/64); c2=v%64; c1=int(v/64)
      out=out substr(b,c1+1,1) substr(b,c2+1,1) substr(b,c3+1,1) substr(b,c4+1,1)
    }
    v=(((h[substr(s,61,1)]*16+h[substr(s,62,1)])*16+h[substr(s,63,1)])*16+h[substr(s,64,1)])*4
    c3=v%64; v=int(v/64); c2=v%64; c1=int(v/64)
    print out substr(b,c1+1,1) substr(b,c2+1,1) substr(b,c3+1,1) "="
  }'
}
"#;

/// Build the static musl binary, verify ELF architecture and static linkage BEFORE
/// zipping, create the deterministic `bootstrap` zip (mode 0755, mtime 1980-01-01,
/// `zip -X -D`), and bind `zip_out` and `local_sha` (base64 SHA-256).
///
/// Requires `PRELUDE_HELPERS` to have been emitted earlier in the script.
pub(crate) fn build_and_package_snippet(s: &LambdaFunction) -> String {
    let target = musl_target(&s.arch).unwrap_or("x86_64-unknown-linux-musl");
    let arch_re = elf_machine_regex(&s.arch).unwrap_or("^$");
    let crate_q = sh_squote(&s.crate_path);
    let bin_q = sh_squote(&s.bin);
    let target_q = sh_squote(target);
    let arch_re_q = sh_squote(arch_re);
    let rel_bin = sh_squote(&format!("{target}/release/{}", s.bin));

    format!(
        "{HEX_TO_B64_HELPER}\
         checkout=\"$(pwd -P)\" || die 'checkout-pwd-failed'\n\
         cdir=\"$(cd {crate_q} && pwd -P)\" || die 'lambda-crate-missing'\n\
         remap=\"--remap-path-prefix=${{checkout}}=/forjar-src --remap-path-prefix=${{cdir}}=/forjar-src\"\n\
         if [ -n \"${{RUSTFLAGS:-}}\" ]; then\n  \
         rflags=\"${{RUSTFLAGS}} ${{remap}}\"\n\
         else\n  \
         rflags=\"${{remap}}\"\n\
         fi\n\
         (cd {crate_q} && RUSTFLAGS=\"$rflags\" cargo build --release --locked --target {target_q} --bin {bin_q}) >/dev/null 2>\"$errf\" \
         || {{ show_err; die 'lambda-build-failed'; }}\n\
         rel_bin={rel_bin}\n\
         if [ -n \"${{CARGO_TARGET_DIR:-}}\" ] && [ -f \"${{CARGO_TARGET_DIR}}/${{rel_bin}}\" ]; then\n  \
         built=\"${{CARGO_TARGET_DIR}}/${{rel_bin}}\"\n\
         elif [ -n \"${{CARGO_TARGET_DIR:-}}\" ] && [ -f \"${{cdir}}/${{CARGO_TARGET_DIR}}/${{rel_bin}}\" ]; then\n  \
         built=\"${{cdir}}/${{CARGO_TARGET_DIR}}/${{rel_bin}}\"\n\
         elif [ -f \"${{cdir}}/target/${{rel_bin}}\" ]; then\n  \
         built=\"${{cdir}}/target/${{rel_bin}}\"\n\
         elif [ -f \"${{checkout}}/target/${{rel_bin}}\" ]; then\n  \
         built=\"${{checkout}}/target/${{rel_bin}}\"\n\
         else\n  \
         die 'lambda-binary-missing'\n\
         fi\n\
         elf_h=\"$(readelf -h \"$built\" 2>\"$errf\")\" || {{ show_err; die 'elf-readelf-failed'; }}\n\
         printf '%s\\n' \"$elf_h\" | grep -Eq {arch_re_q} || die 'elf-wrong-arch'\n\
         elf_l=\"$(readelf -l \"$built\" 2>\"$errf\")\" || {{ show_err; die 'elf-readelf-failed'; }}\n\
         if printf '%s\\n' \"$elf_l\" | grep -Eq '^[[:space:]]*(PT_)?INTERP([[:space:]]|$)'; then\n  \
         die 'elf-not-static-interp'\n\
         fi\n\
         if printf '%s\\n' \"$elf_l\" | grep -Eq '^[[:space:]]*(PT_)?DYNAMIC([[:space:]]|$)'; then\n  \
         die 'elf-not-static-dynamic'\n\
         fi\n\
         elf_d=\"$(readelf -d \"$built\" 2>\"$errf\")\" || {{ show_err; die 'elf-readelf-failed'; }}\n\
         if printf '%s\\n' \"$elf_d\" | grep -Eq '(Dynamic section at offset|DynamicSection|^[[:space:]]*0x[0-9a-fA-F]+[[:space:]]+\\(|\\(NEEDED\\)|\\(SONAME\\)|\\(RPATH\\)|\\(RUNPATH\\))'; then\n  \
         die 'elf-has-dynamic-section'\n\
         fi\n\
         stage=\"$work/stage\"\n\
         zip_out=\"$work/bootstrap.zip\"\n\
         mkdir -p \"$stage\" || die 'zip-stage-failed'\n\
         cp \"$built\" \"$stage/bootstrap\" || die 'zip-stage-failed'\n\
         chmod 0755 \"$stage/bootstrap\" || die 'zip-chmod-failed'\n\
         touch -t {mtime} \"$stage/bootstrap\" || die 'zip-touch-failed'\n\
         (cd \"$stage\" && zip -q -X -D \"$zip_out\" bootstrap) >/dev/null 2>\"$errf\" \
         || {{ show_err; die 'zip-build-failed'; }}\n\
         zip_hex=\"$(sha256sum \"$zip_out\" 2>\"$errf\" | cut -c1-64)\" || {{ show_err; die 'zip-sha256-failed'; }}\n\
         printf '%s\\n' \"$zip_hex\" | grep -Eq '^[0-9a-f]{{64}}$' || die 'zip-sha256-malformed'\n\
         local_sha=\"$(hex_to_b64 \"$zip_hex\")\"\n\
         [ \"${{#local_sha}}\" -eq 44 ] || die 'zip-sha256-malformed'\n",
        mtime = FIXED_MTIME_TOUCH,
    )
}
