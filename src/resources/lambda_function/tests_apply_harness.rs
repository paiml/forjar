//! Stateful fake `cargo`, `readelf`, and `aws lambda` harness for `tests_apply.rs` (W08c #1660).

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

const FAKE_CARGO: &str = r#"#!/bin/sh
target=''; bin=''; tdir='target'
while [ "$#" -gt 0 ]; do
  case "$1" in
    --target) target="$2"; shift 2;;
    --target-dir) tdir="$2"; shift 2;;
    --bin) bin="$2"; shift 2;;
    *) shift;;
  esac
done
out="${tdir}/${target}/release/${bin}"
mkdir -p "$(dirname "$out")"
cp src.bin "$out"
chmod 0644 "$out"
"#;

/// Hermetic fake `zip` shim validating exact `-q -X -D` flags and single executable `bootstrap` input.
pub(super) const FAKE_ZIP: &str = r#"#!/bin/sh
[ "$1" = "-q" ] && [ "$2" = "-X" ] && [ "$3" = "-D" ] || { echo "unexpected zip flags: $*" >&2; exit 2; }
shift 3
out="$1"; shift
[ "$#" -eq 1 ] && [ "$1" = "bootstrap" ] && [ -x "$1" ] || { echo "unexpected zip input: $*" >&2; exit 2; }
cat "$1" > "$out"
"#;

const FAKE_READELF: &str = r#"#!/bin/sh
mode="${FAKE_READELF:-arm64}"
case "$1" in
  -h)
    echo 'ELF Header:'
    case "$mode" in
      *arm64*) echo '  Machine:                           AArch64';;
      *x86_64*) echo '  Machine:                           Advanced Micro Devices X86-64';;
    esac;;
  -l)
    echo 'Program Headers:'
    echo '  LOAD 0x0 0x0 0x0 0x1 0x1 R E 0x1000'
    case "$mode" in
      *interp*) echo '  INTERP 0x0 0x0 0x0 0x1 0x1 R 0x1';;
    esac;;
  -d) echo 'There is no dynamic section in this file.';;
esac
"#;

/// Stateful fake `aws lambda` backed by files in `$FAKE_STATE`.
/// Supports failure injection via `$FAKE_FAIL` and bad published sha via `$FAKE_BAD_SHA=1`.
const FAKE_AWS: &str = r#"#!/bin/sh
set -u
printf 'aws %s\n' "$*" >> "$FAKE_LOG"
[ "$1" = lambda ] || { echo 'unexpected service' >&2; exit 255; }
op="$2"; shift 2
st="$FAKE_STATE"
mkdir -p "$st"

json_env_query() {
  awk -v key="$1" '
  function unesc(s,   i,c,o) {
    o=""; i=1
    while (i <= length(s)) {
      c = substr(s, i, 1)
      if (c == "\\" && i < length(s)) { i++; o = o substr(s, i, 1) }
      else { o = o c }
      i++
    }
    return o
  }
  {
    sub(/^.*"Variables"[[:space:]]*:[[:space:]]*\{/, "")
    sub(/\}[[:space:]]*\}[[:space:]]*$/, "")
    n = 0; p = 1; len = length($0)
    while (p <= len) {
      while (p <= len && substr($0,p,1) ~ /[[:space:],]/) p++
      if (p > len || substr($0,p,1) != "\"") break
      p++; ks = p
      while (p <= len && substr($0,p,1) != "\"") { if (substr($0,p,1)=="\\") p++; p++ }
      k = unesc(substr($0, ks, p - ks)); p++
      while (p <= len && substr($0,p,1) ~ /[[:space:]:]/) p++
      if (substr($0,p,1) != "\"") break
      p++; vs = p
      while (p <= len && substr($0,p,1) != "\"") { if (substr($0,p,1)=="\\") p++; p++ }
      v = unesc(substr($0, vs, p - vs)); p++
      kv[k] = v; seen[k] = 1; n++
    }
    if (key == "__LEN__") { print n }
    else if (substr(key, 1, 8) == "__HAS__:") { print (seen[substr(key, 9)] ? "True" : "False") }
    else if (seen[key]) { print kv[key] }
    else { print "None" }
  }' "$2"
}

zip_sha_b64() {
  zpath="${1#fileb://}"
  hex="$(sha256sum "$zpath" | cut -c1-64)"
  printf '%s\n' "$hex" | awk 'BEGIN{
    b="ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
    for(i=0;i<16;i++) h[substr("0123456789abcdef",i+1,1)]=i
  }{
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

fail_if() {
  if [ "${FAKE_FAIL:-}" = "$1" ]; then
    echo "An error occurred (InjectedFailure) when calling $1" >&2
    exit 255
  fi
}

next_ver() {
  v=0
  [ -f "$st/ver" ] && v="$(cat "$st/ver")"
  v=$((v + 1))
  printf '%s' "$v" > "$st/ver"
  cp "$st/latest.cfg" "$st/v${v}.cfg"
  cp "$st/latest.env" "$st/v${v}.env"
  printf '%s' "$v"
}

fn=''; qual=''; query=''; rt=''; hd=''; arch=''; role=''; mem=''; to=''; tr=''; envj='{"Variables":{}}'; zf=''; aname=''; fver=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --function-name) fn="$2"; shift 2;;
    --qualifier) qual="$2"; shift 2;;
    --query) query="$2"; shift 2;;
    --runtime) rt="$2"; shift 2;;
    --handler) hd="$2"; shift 2;;
    --architectures) arch="$2"; shift 2;;
    --role) role="$2"; shift 2;;
    --memory-size) mem="$2"; shift 2;;
    --timeout) to="$2"; shift 2;;
    --tracing-config) tr="${2#Mode=}"; shift 2;;
    --environment) envj="$2"; shift 2;;
    --zip-file) zf="$2"; shift 2;;
    --name) aname="$2"; shift 2;;
    --function-version) fver="$2"; shift 2;;
    function-active-v2|function-updated-v2) subw="$1"; shift;;
    *) shift;;
  esac
done

case "$op" in
  get-function-configuration)
    if [ "${FAKE_FAIL:-}" = "lookup-denied" ]; then
      echo 'An error occurred (AccessDeniedException) when calling GetFunctionConfiguration' >&2; exit 255
    fi
    if [ ! -f "$st/latest.cfg" ]; then
      echo 'An error occurred (ResourceNotFoundException): Function not found' >&2; exit 254
    fi
    slot='latest'
    if [ -n "$qual" ]; then
      if [ -f "$st/alias_${qual}" ]; then
        slot="v$(cat "$st/alias_${qual}")"
      else
        echo 'An error occurred (ResourceNotFoundException): Alias not found' >&2; exit 254
      fi
    fi
    case "$query" in
      FunctionName) printf '%s\n' "$fn";;
      'length(Environment.Variables)')
        if [ "$(json_env_query '__LEN__' "$st/${slot}.env")" = 0 ]; then
          echo 'In function length(), invalid type for value: None, expected one of: ['"'"'string'"'"', '"'"'array'"'"', '"'"'object'"'"']' >&2
          exit 255
        fi
        json_env_query '__LEN__' "$st/${slot}.env";;
      'length(Environment.Variables || `{}`)')
        json_env_query '__LEN__' "$st/${slot}.env";;
      'contains(keys(Environment.Variables || `{}`), '"'"*"'"')')
        k="${query#*, }"; k="${k%)}"; k="${k#?}"; k="${k%?}"
        json_env_query "__HAS__:${k}" "$st/${slot}.env";;
      Environment.Variables.*) json_env_query "${query#Environment.Variables.}" "$st/${slot}.env";;
      *) cat "$st/${slot}.cfg";;
    esac;;
  create-function)
    fail_if 'create-function'
    sha="$(zip_sha_b64 "$zf")"
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$sha" "$rt" "$hd" "$arch" "$role" "$mem" "$to" "$tr" > "$st/latest.cfg"
    printf '%s\n' "$envj" > "$st/latest.env"
    v="$(next_ver)"
    out_sha="$sha"
    [ "${FAKE_BAD_SHA:-0}" = 1 ] && out_sha='AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA='
    printf '%s\t%s\n' "$v" "$out_sha";;
  update-function-configuration)
    fail_if 'update-function-configuration'
    cur="$(cat "$st/latest.cfg")"
    old_sha="$(printf '%s' "$cur" | cut -f1)"
    old_arch="$(printf '%s' "$cur" | cut -f4)"
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$old_sha" "$rt" "$hd" "$old_arch" "$role" "$mem" "$to" "$tr" > "$st/latest.cfg"
    printf '%s\n' "$envj" > "$st/latest.env";;
  update-function-code)
    fail_if 'update-function-code'
    sha="$(zip_sha_b64 "$zf")"
    cur="$(cat "$st/latest.cfg")"
    old_rt="$(printf '%s' "$cur" | cut -f2)"
    old_hd="$(printf '%s' "$cur" | cut -f3)"
    old_role="$(printf '%s' "$cur" | cut -f5)"
    old_mem="$(printf '%s' "$cur" | cut -f6)"
    old_to="$(printf '%s' "$cur" | cut -f7)"
    old_tr="$(printf '%s' "$cur" | cut -f8)"
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$sha" "$old_rt" "$old_hd" "$arch" "$old_role" "$old_mem" "$old_to" "$old_tr" > "$st/latest.cfg"
    v="$(next_ver)"
    out_sha="$sha"
    [ "${FAKE_BAD_SHA:-0}" = 1 ] && out_sha='AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA='
    printf '%s\t%s\n' "$v" "$out_sha";;
  publish-version)
    fail_if 'publish-version'
    sha="$(cut -f1 "$st/latest.cfg")"
    v="$(next_ver)"
    out_sha="$sha"
    [ "${FAKE_BAD_SHA:-0}" = 1 ] && out_sha='AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA='
    printf '%s\t%s\n' "$v" "$out_sha";;
  get-alias)
    if [ "${FAKE_FAIL:-}" = "alias-denied" ]; then
      echo 'An error occurred (AccessDeniedException) when calling GetAlias' >&2; exit 255
    fi
    if [ -f "$st/alias_${aname}" ]; then
      cat "$st/alias_${aname}"; printf '\n'
    else
      echo 'An error occurred (ResourceNotFoundException): Alias not found' >&2; exit 254
    fi;;
  create-alias)
    fail_if 'create-alias'
    printf '%s' "$fver" > "$st/alias_${aname}";;
  update-alias)
    fail_if 'update-alias'
    printf '%s' "$fver" > "$st/alias_${aname}";;
  delete-function)
    fail_if 'delete-function'
    rm -rf "$st"; mkdir -p "$st";;
  wait)
    wc=0
    [ -f "$st/waits" ] && wc="$(cat "$st/waits")"
    wc=$((wc + 1))
    printf '%s' "$wc" > "$st/waits"
    fail_if "${subw:-wait}"
    fail_if "wait-${wc}";;
esac
"#;

pub(super) struct StatefulHarness {
    root: PathBuf,
    bin_dir: PathBuf,
    checkout: PathBuf,
    pub(super) state_dir: PathBuf,
    log: PathBuf,
}

impl StatefulHarness {
    pub(super) fn new(tag: &str) -> Self {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "forjar-lambda-ap-{}-{seq}-{tag}",
            std::process::id()
        ));
        let bin_dir = root.join("bin");
        let checkout = root.join("repo");
        let state_dir = root.join("aws_state");
        std::fs::create_dir_all(&bin_dir).expect("mkdir bin");
        std::fs::create_dir_all(checkout.join("crates/receiver")).expect("mkdir crate");
        std::fs::create_dir_all(&state_dir).expect("mkdir state");
        std::fs::write(checkout.join("crates/receiver/src.bin"), b"elf-payload-v1")
            .expect("write src");
        let h = Self {
            log: root.join("calls.log"),
            root,
            bin_dir,
            checkout,
            state_dir,
        };
        h.write_exe("cargo", FAKE_CARGO);
        h.write_exe("readelf", FAKE_READELF);
        h.write_exe("zip", FAKE_ZIP);
        h.write_exe("aws", FAKE_AWS);
        h
    }

    fn write_exe(&self, name: &str, body: &str) {
        let p = self.bin_dir.join(name);
        std::fs::write(&p, body).expect("write exe");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    fn clear_log(&self) {
        let _ = std::fs::remove_file(&self.log);
        let _ = std::fs::remove_file(self.state_dir.join("waits"));
    }

    pub(super) fn set_src(&self, bytes: &[u8]) {
        std::fs::write(self.checkout.join("crates/receiver/src.bin"), bytes).expect("write src");
    }

    pub(super) fn alias_ver(&self, alias: &str) -> Option<String> {
        std::fs::read_to_string(self.state_dir.join(format!("alias_{alias}"))).ok()
    }

    pub(super) fn run_with(
        &self,
        script: &str,
        env_vars: &[(&str, &str)],
    ) -> (i32, String, String, String) {
        self.clear_log();
        let path = format!(
            "{}:{}",
            self.bin_dir.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut cmd = Command::new("sh");
        cmd.args(["-c", script])
            .current_dir(&self.checkout)
            .env("PATH", path)
            .env("FAKE_LOG", &self.log)
            .env("FAKE_STATE", &self.state_dir)
            .env_remove("CARGO_TARGET_DIR");
        for (k, v) in env_vars {
            cmd.env(k, v);
        }
        let out = cmd.output().expect("sh runs");
        let calls = std::fs::read_to_string(&self.log).unwrap_or_default();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
            calls,
        )
    }
}

impl Drop for StatefulHarness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(super) fn has_aws_write(calls: &str) -> bool {
    [
        "create-function",
        "update-function-configuration",
        "update-function-code",
        "publish-version",
        "create-alias",
        "update-alias",
        "delete-function",
    ]
    .iter()
    .any(|op| calls.contains(op))
}
