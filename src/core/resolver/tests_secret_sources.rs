//! #1337: the one secret-source scanner every output surface asks.
//! Each case is a spelling an earlier pre-check let through.

use super::secret_sources::text_secret_sources;
use super::template::{resolve_template_tainted, EXPORT_REDACTED_SECRET_PROVIDER};
use crate::core::types::SecretsConfig;
use std::collections::HashMap;

type Params = HashMap<String, serde_yaml_ng::Value>;

fn params(pairs: &[(&str, &str)]) -> Params {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), serde_yaml_ng::Value::String(v.to_string())))
        .collect()
}

#[test]
fn env_with_space_before_the_paren_is_found() {
    for t in [
        "{{ env (\"TOKEN\") }}",
        "{{env\t(\"TOKEN\")}}",
        "{{ default( env ( \"A\" ), \"b\") }}",
    ] {
        assert!(text_secret_sources(t, &Params::new()).env, "{t}");
    }
}

#[test]
fn ciphertext_reached_through_function_arguments_is_found() {
    let p = params(&[("tok", "ENC[age,YWJj]")]);
    for t in [
        "{{ trim(params.tok) }}",
        "{{default(params.tok,\"x\")}}",
        "{{ upper( params.tok ) }}",
        "{{params.tok}}",
    ] {
        assert!(text_secret_sources(t, &p).ciphertext, "{t}");
    }
}

#[test]
fn data_source_values_are_followed() {
    let p = params(&[("__data__cred", "ENC[age,YWJj]"), ("__data__host", "web1")]);
    assert!(text_secret_sources("{{ data.cred }}", &p).ciphertext);
    assert!(!text_secret_sources("{{ data.host }}", &p).any());
}

#[test]
fn params_chain_to_a_secret_reference() {
    let p = params(&[("a", "{{params.b}}"), ("b", "{{ secrets.db }}")]);
    assert!(text_secret_sources("{{params.a}}", &p).secret_ref);
}

#[test]
fn plain_templates_are_not_secret_bearing() {
    let p = params(&[("host", "web1")]);
    for t in [
        "{{params.host}}",
        "{{ upper(params.host) }}",
        "plain",
        "{{machine.m.addr}}",
    ] {
        assert!(!text_secret_sources(t, &p).any(), "{t}");
    }
}

/// `plan --output-dir` wrote the live value of `env()` into its scripts.
#[test]
#[allow(clippy::disallowed_methods)]
fn export_provider_shows_env_by_name() {
    std::env::set_var("FJ1337_EXPORT_ENV_PROBE", "live-env-value-1337");
    let cfg = SecretsConfig {
        provider: Some(EXPORT_REDACTED_SECRET_PROVIDER.into()),
        ..Default::default()
    };
    for t in [
        "{{ env(\"FJ1337_EXPORT_ENV_PROBE\") }}",
        "{{ default(env (\"FJ1337_EXPORT_ENV_PROBE\"), \"x\") }}",
    ] {
        let (out, tainted) =
            resolve_template_tainted(t, &Params::new(), &Default::default(), &cfg).unwrap();
        assert!(!out.contains("live-env-value-1337"), "{t} -> {out}");
        assert_eq!(out, "FORJAR_REDACTED_ENV");
        assert!(tainted);
    }
}

const ENV_CFG: &str = "version: \"1.0\"\nname: t\nmachines:\n  m:\n    hostname: m\n    addr: 127.0.0.1\nresources:\n  a:\n    type: file\n    machine: m\n    path: /tmp/fj1337-a\n    content: \"t={{ env(\\\"FJ1337_SHOW_PROBE\\\") }}\"\n  b:\n    type: file\n    machine: m\n    path: \"/tmp/{{params.n}}\"\n    content: plain\nparams:\n  n: web\n";

/// #1337: `show`, `explain` and the MCP show tool printed the RESOLVED
/// resource, so an `env()` value (or a secret, or decrypted ciphertext) went
/// to stdout. They now print a secret-bearing resource as declared.
#[test]
#[allow(clippy::disallowed_methods)]
fn display_shows_secret_bearing_resources_as_declared() {
    std::env::set_var("FJ1337_SHOW_PROBE", "show-env-value-1337");
    let cfg = crate::core::parser::parse_config(ENV_CFG).expect("parse");
    let (a, withheld) =
        super::resolve_for_display(&cfg.resources["a"], &cfg.params, &cfg.machines).unwrap();
    assert!(withheld);
    let shown = serde_yaml_ng::to_string(&a).unwrap();
    assert!(!shown.contains("show-env-value-1337"), "{shown}");
    assert!(shown.contains("env("), "{shown}");
    let (b, withheld) =
        super::resolve_for_display(&cfg.resources["b"], &cfg.params, &cfg.machines).unwrap();
    assert!(!withheld);
    assert_eq!(b.path.as_deref(), Some("/tmp/web"));
}

/// #1337: `forjar codegen` printed the resolved apply script to stdout.
#[test]
#[allow(clippy::disallowed_methods)]
fn codegen_refuses_a_secret_bearing_resource() {
    std::env::set_var("FJ1337_SHOW_PROBE", "show-env-value-1337");
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("forjar.yaml");
    std::fs::write(&file, ENV_CFG).expect("write");
    let err = crate::core::codegen::emit_for_cli(&file, "a", "apply").unwrap_err();
    assert!(err.contains("carries a secret"), "{err}");
    crate::core::codegen::emit_for_cli(&file, "b", "apply").expect("plain resource emits");
}
