//! FJ-SERVERLESS-001 W24: `forjar new function` scaffold generator (§6.1–§6.3).

use crate::core::error::ForjarError;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fmt, fs};

/// Minimum allowed function memory allocation in megabytes.
pub const MIN_MEMORY_MB: u32 = 128;
/// Maximum timeout in seconds for functions exposing a public endpoint (SHACL N11).
pub const MAX_PUBLIC_TIMEOUT_S: u32 = 10;

/// Configuration for scaffolding a new provider-neutral serverless function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaffoldConfig {
    pub name: String,
    pub with_queue: bool,
    pub public_endpoint: bool,
    pub memory_mb: u32,
    pub timeout_s: u32,
}

/// Typed errors returned by function scaffold validation, rendering, and disk writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScaffoldError {
    InvalidName(String),
    InvalidTimeout(String),
    InvalidMemory(u32),
    AlreadyExists(PathBuf),
    Io(String),
}

impl fmt::Display for ScaffoldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName(n) => write!(f, "invalid function name '{n}'"),
            Self::InvalidTimeout(msg) => write!(f, "invalid function timeout: {msg}"),
            Self::InvalidMemory(mb) => write!(f, "memory {mb} MB below minimum {MIN_MEMORY_MB} MB"),
            Self::AlreadyExists(p) => write!(f, "refusing to overwrite '{}'", p.display()),
            Self::Io(msg) => write!(f, "scaffold I/O error: {msg}"),
        }
    }
}

impl std::error::Error for ScaffoldError {}

impl From<ScaffoldError> for ForjarError {
    fn from(err: ScaffoldError) -> Self {
        match &err {
            ScaffoldError::Io(_) => ForjarError::other(err.to_string()),
            _ => ForjarError::validation(err.to_string()),
        }
    }
}

fn is_kebab_byte(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
}

/// Enforce valid kebab-case Rust/forjar function identifier (`^[a-z][a-z0-9-]{1,47}$`),
/// rejecting `--`, trailing `-`, path separators, `..`, and control characters.
pub fn validate_function_name(name: &str) -> Result<(), ScaffoldError> {
    let b = name.as_bytes();
    let ok = (2..=48).contains(&b.len())
        && b.first().is_some_and(u8::is_ascii_lowercase)
        && b.iter().copied().all(is_kebab_byte)
        && !name.ends_with('-')
        && !name.contains("--");
    if ok {
        Ok(())
    } else {
        Err(ScaffoldError::InvalidName(name.into()))
    }
}

fn validate_config(cfg: &ScaffoldConfig) -> Result<(), ScaffoldError> {
    validate_function_name(&cfg.name)?;
    if cfg.memory_mb < MIN_MEMORY_MB {
        return Err(ScaffoldError::InvalidMemory(cfg.memory_mb));
    }
    if cfg.timeout_s == 0 {
        return Err(ScaffoldError::InvalidTimeout(
            "timeout_s must be >= 1".into(),
        ));
    }
    if cfg.public_endpoint && cfg.timeout_s > MAX_PUBLIC_TIMEOUT_S {
        return Err(ScaffoldError::InvalidTimeout(format!(
            "public endpoint timeout_s {} exceeds {}s (N11)",
            cfg.timeout_s, MAX_PUBLIC_TIMEOUT_S
        )));
    }
    Ok(())
}

fn render_cargo_toml(name: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [[bin]]\nname = \"{name}\"\npath = \"src/main.rs\"\n"
    )
}

fn render_main_rs(name: &str) -> String {
    format!(
        "//! Dual entry adapter for `{name}`: Lambda Runtime API or HTTP `PORT`.\n\
         use std::env;\nuse std::io::{{Read, Write}};\nuse std::net::TcpListener;\n\n\
         fn handle(payload: &str) -> String {{\n    \
         format!(\"{{\\\"function\\\":\\\"{name}\\\",\\\"bytes\\\":{{}}}}\", payload.len())\n}}\n\n\
         fn run_http(port: &str) -> std::io::Result<()> {{\n    \
         let listener = TcpListener::bind(format!(\"127.0.0.1:{{port}}\"))?;\n    \
         for mut stream in listener.incoming().flatten() {{\n        \
         let mut buf = [0u8; 4096];\n        \
         let n = stream.read(&mut buf).unwrap_or(0);\n        \
         let body = handle(&String::from_utf8_lossy(&buf[..n]));\n        \
         let resp = format!(\"HTTP/1.1 200 OK\\r\\nContent-Length: {{}}\\r\\n\\r\\n{{body}}\", body.len());\n        \
         let _ = stream.write_all(resp.as_bytes());\n    }}\n    Ok(())\n}}\n\n\
         fn main() -> std::io::Result<()> {{\n    \
         if let Ok(api) = env::var(\"AWS_LAMBDA_RUNTIME_API\") {{\n        \
         let _ = handle(&api);\n        return Ok(());\n    }}\n    \
         let port = env::var(\"PORT\").unwrap_or_else(|_| \"8080\".into());\n    \
         run_http(&port)\n}}\n"
    )
}

fn render_identity_yaml(cfg: &ScaffoldConfig) -> String {
    let n = &cfg.name;
    let mut g = format!(
        "      - {{to: {n}-logs, verbs: [write]}}\n      - {{to: tracing, verbs: [write]}}\n"
    );
    if cfg.with_queue {
        g.push_str(&format!(
            "      - {{to: {n}-queue, verbs: [send]}}\n      - {{to: {n}-dlq, verbs: [send]}}\n"
        ));
    }
    if cfg.public_endpoint {
        g.push_str(&format!(
            "      - {{to: secret:fleet/{n}-webhook-secret, verbs: [read]}}\n"
        ));
    }
    format!(
        "  {n}-id:\n    type: service_identity\n    provider: local\n    machine: localhost\n    \
         identity_name: {n}\n    identity_for: function\n    identity_grants:\n{g}"
    )
}

fn render_function_yaml(cfg: &ScaffoldConfig) -> String {
    let n = &cfg.name;
    let mut out = format!(
        "  {n}:\n    type: function\n    provider: local\n    machine: localhost\n    \
         fn_name: {n}\n    fn_crate: .\n    fn_binary: target/release/{n}\n    \
         fn_arch: x86_64\n    fn_memory_mb: {}\n    fn_timeout_s: {}\n    \
         fn_identity: {n}-id\n    fn_log_sink: {n}-logs\n    fn_tracing: true\n    \
         fn_release_channel: live\n    fn_keep_revisions: 5\n    fn_envelope: trimmed\n",
        cfg.memory_mb, cfg.timeout_s
    );
    if cfg.public_endpoint {
        out.push_str(&format!(
            "    fn_endpoint:\n      public: true\n      verify: github_hmac_sha256\n      \
             verify_secret: fleet/{n}-webhook-secret\n      max_body_kb: 512\n"
        ));
    }
    out
}

fn render_queue_yaml(n: &str) -> String {
    format!(
        "  {n}-dlq:\n    type: queue\n    provider: local\n    machine: localhost\n    \
         queue_name: {n}-dlq\n    queue_ordered: true\n    queue_encrypted: true\n    \
         queue_retention_s: 1209600\n    queue_is_dead_letter: true\n\
         \n  {n}-queue:\n    type: queue\n    provider: local\n    machine: localhost\n    \
         queue_name: {n}-queue\n    queue_ordered: true\n    queue_dedup: message_id\n    \
         queue_ack_timeout_s: 180\n    queue_consumer_timeout_s: 30\n    queue_long_poll_s: 20\n    \
         queue_retention_s: 345600\n    queue_encrypted: true\n    \
         queue_dead_letter: {n}-dlq\n    queue_max_deliveries: 5\n"
    )
}

fn render_forjar_yaml(cfg: &ScaffoldConfig) -> String {
    let n = &cfg.name;
    let mut out = format!(
        "version: \"1.0\"\nname: {n}\nmachines:\n  localhost:\n    hostname: localhost\n    \
         addr: 127.0.0.1\nresources:\n"
    );
    out.push_str(&render_identity_yaml(cfg));
    out.push_str(&format!(
        "\n  {n}-logs:\n    type: log_sink\n    provider: local\n    machine: localhost\n    \
         log_name: {n}\n    log_retention_days: 30\n\n"
    ));
    out.push_str(&render_function_yaml(cfg));
    if cfg.with_queue {
        out.push('\n');
        out.push_str(&render_queue_yaml(n));
    }
    out
}

fn render_makefile() -> String {
    ".PHONY: check test plan apply\n\
     \ncheck:\n\tforjar validate --shapes -f forjar.yaml\n\
     \ntest:\n\tcargo test --locked\n\
     \nplan:\n\tforjar plan --rendered --provider local -f forjar.yaml\n\
     \napply:\n\tforjar apply -f forjar.yaml\n"
        .into()
}

fn render_handler_contract(name: &str) -> String {
    format!(
        "metadata:\n  id: {name}-handler-v1\n  function: {name}\n  references:\n    \
         - FJ-SERVERLESS-001\nequations:\n  handle:\n    domain: \"raw UTF-8 payload\"\n    \
         codomain: \"deterministic JSON\"\nproof_obligations:\n  - id: PO-01\n    \
         statement: \"handler never panics\"\nfalsification_tests:\n  - id: FT-01\n    \
         target: \"handle(\\\"\\\") returns valid JSON\"\nqa_gate:\n  min_coverage_pct: 95\n"
    )
}

/// Render a deterministic map of relative file paths to contents for a fresh function project.
pub fn render_function_scaffold(
    cfg: &ScaffoldConfig,
) -> Result<BTreeMap<String, String>, ScaffoldError> {
    validate_config(cfg)?;
    Ok(BTreeMap::from([
        ("Cargo.toml".into(), render_cargo_toml(&cfg.name)),
        ("src/main.rs".into(), render_main_rs(&cfg.name)),
        ("forjar.yaml".into(), render_forjar_yaml(cfg)),
        ("Makefile".into(), render_makefile()),
        (
            "contracts/handler.yaml".into(),
            render_handler_contract(&cfg.name),
        ),
    ]))
}

fn io_err(e: std::io::Error) -> ScaffoldError {
    ScaffoldError::Io(e.to_string())
}

fn check_target_empty(target: &Path) -> Result<(), ScaffoldError> {
    if target.exists() {
        let meta = fs::metadata(target).map_err(io_err)?;
        if meta.is_dir() || meta.len() > 0 {
            return Err(ScaffoldError::AlreadyExists(target.to_path_buf()));
        }
    }
    Ok(())
}

/// Write a fresh function scaffold into `dir`, refusing to overwrite any non-empty target file.
pub fn write_function_scaffold(
    dir: &Path,
    cfg: &ScaffoldConfig,
) -> Result<Vec<PathBuf>, ScaffoldError> {
    let files = render_function_scaffold(cfg)?;
    for rel in files.keys() {
        check_target_empty(&dir.join(rel))?;
    }
    let mut written = Vec::with_capacity(files.len());
    for (rel, content) in files {
        let target = dir.join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io_err)?;
        }
        fs::write(&target, content).map_err(io_err)?;
        written.push(target);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::{ScaffoldError as E, *};
    use crate::core::error::ErrorClass as C;

    fn cfg(with_queue: bool, public_endpoint: bool) -> ScaffoldConfig {
        ScaffoldConfig {
            name: "webhook-receiver".into(),
            with_queue,
            public_endpoint,
            memory_mb: 256,
            timeout_s: 5,
        }
    }

    #[test]
    fn full_scaffold_generates_five_valid_files_without_forbidden_stanzas() {
        let files = render_function_scaffold(&cfg(true, true)).expect("valid");
        let keys: Vec<&str> = files.keys().map(String::as_str).collect();
        let want = [
            "Cargo.toml",
            "Makefile",
            "contracts/handler.yaml",
            "forjar.yaml",
            "src/main.rs",
        ];
        assert_eq!(keys, want);
        let y: serde_yaml_ng::Value = serde_yaml_ng::from_str(&files["forjar.yaml"]).expect("yaml");
        let r = y["resources"].as_mapping().expect("resources");
        for s in ["-id", "-logs", "", "-queue", "-dlq"] {
            assert!(r.contains_key(format!("webhook-receiver{s}")));
        }
        let f = &y["resources"]["webhook-receiver"];
        assert_eq!(
            y["resources"]["webhook-receiver-logs"]["log_retention_days"],
            30
        );
        assert_eq!(
            (&f["fn_tracing"], &f["fn_release_channel"]),
            (&true.into(), &"live".into())
        );
        assert_eq!(f["fn_endpoint"]["public"], true);
        let c: serde_yaml_ng::Value =
            serde_yaml_ng::from_str(&files["contracts/handler.yaml"]).expect("contract");
        assert_eq!(c["metadata"]["function"], "webhook-receiver");
        assert!(!files["Makefile"].contains("cargo lambda deploy"));
        assert!(!files["Cargo.toml"].contains("[package.metadata.lambda]"));
        assert!(
            files["src/main.rs"].contains("AWS_LAMBDA_RUNTIME_API")
                && files["src/main.rs"].contains("PORT")
        );
    }

    #[test]
    fn minimal_scaffold_omits_optional_queue_and_endpoint() {
        let mut c = cfg(false, false);
        c.timeout_s = 30;
        let files = render_function_scaffold(&c).expect("private timeout ok");
        let y: serde_yaml_ng::Value = serde_yaml_ng::from_str(&files["forjar.yaml"]).expect("yaml");
        assert!(y["resources"].get("webhook-receiver-queue").is_none());
        assert!(y["resources"]["webhook-receiver"]
            .get("fn_endpoint")
            .is_none());
    }

    #[test]
    fn write_scaffold_persists_and_refuses_second_write() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let c = cfg(true, true);
        let paths = write_function_scaffold(tmp.path(), &c).expect("first write");
        assert_eq!(paths.len(), 5);
        assert!(paths.iter().all(|p| p.is_file()));
        assert!(matches!(
            write_function_scaffold(tmp.path(), &c),
            Err(E::AlreadyExists(_))
        ));
    }

    #[test]
    fn rejects_invalid_names_memory_and_timeouts() {
        let bad_names = [
            "", "a", "BadName", "../evil", "a/b", "a--b", "lead-", "a\nb",
        ];
        for bad in bad_names {
            assert_eq!(validate_function_name(bad), Err(E::InvalidName(bad.into())));
        }
        assert!(validate_function_name("ok-fn-1").is_ok());

        let mut c = cfg(false, false);
        c.memory_mb = 64;
        assert_eq!(render_function_scaffold(&c), Err(E::InvalidMemory(64)));

        let mut c = cfg(false, false);
        c.timeout_s = 0;
        assert!(matches!(
            render_function_scaffold(&c),
            Err(E::InvalidTimeout(_))
        ));

        let mut c = cfg(false, true);
        c.timeout_s = 11;
        assert!(matches!(
            render_function_scaffold(&c),
            Err(E::InvalidTimeout(_))
        ));
    }

    #[test]
    fn display_and_forjar_error_conversions_cover_all_variants() {
        let check = |err: E, expected: C, needle: &str| {
            let text = err.to_string();
            assert!(text.contains(needle), "'{text}' missing '{needle}'");
            let fe: ForjarError = err.into();
            assert_eq!((fe.class(), fe.message()), (expected, text.as_str()));
        };
        check(
            E::InvalidName("X".into()),
            C::Validation,
            "invalid function",
        );
        check(E::InvalidTimeout("0".into()), C::Validation, "timeout");
        check(E::InvalidMemory(64), C::Validation, "below minimum 128 MB");
        check(
            E::AlreadyExists("Cargo.toml".into()),
            C::Validation,
            "refusing",
        );
        check(E::Io("disk full".into()), C::Other, "scaffold I/O error");
    }

    #[test]
    fn function_name_length_is_two_to_forty_eight_bytes_inclusive() {
        let at_min = "z9";
        assert!(validate_function_name(at_min).is_ok());
        assert_eq!(validate_function_name("a"), Err(E::InvalidName("a".into())));

        let at_max = format!("a{}", "b".repeat(47));
        assert_eq!(at_max.len(), 48);
        assert!(validate_function_name(&at_max).is_ok());
        let at_max_other = format!("z{}", "0".repeat(47));
        assert_eq!(at_max_other.len(), 48);
        assert!(validate_function_name(&at_max_other).is_ok());

        let over_max = format!("a{}", "c".repeat(48));
        assert_eq!(over_max.len(), 49);
        assert_eq!(
            validate_function_name(&over_max),
            Err(E::InvalidName(over_max.clone()))
        );
        let over_max_other = format!("y{}", "1".repeat(48));
        assert_eq!(over_max_other.len(), 49);
        assert!(validate_function_name(&over_max_other).is_err());
    }
}
