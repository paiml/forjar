//! #1337: the resolver reports whether a substituted value came from a
//! secret-bearing source, so callers decide by provenance, not by spelling.

use super::template::resolve_template_tainted;
use super::*;
use std::collections::HashMap;

fn params(pairs: &[(&str, &str)]) -> HashMap<String, serde_yaml_ng::Value> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), serde_yaml_ng::Value::String(v.to_string())))
        .collect()
}

fn tainted(t: &str, p: &HashMap<String, serde_yaml_ng::Value>) -> Result<bool, String> {
    let machines = indexmap::IndexMap::new();
    resolve_template_tainted(t, p, &machines, &SecretsConfig::default()).map(|(_, tainted)| tainted)
}

#[test]
fn plain_params_are_not_tainted() {
    let p = params(&[("name", "web")]);
    assert_eq!(tainted("host={{params.name}}", &p), Ok(false));
    assert_eq!(tainted("{{ trim(params.name) }}", &p), Ok(false));
    assert_eq!(tainted("{{ default(\"\", \"y\") }}", &p), Ok(false));
}

#[test]
fn env_call_is_tainted_even_when_nested() {
    let p = params(&[]);
    // PATH is set in every test environment.
    assert_eq!(tainted("{{ env(\"PATH\") }}", &p), Ok(true));
    assert_eq!(tainted("{{ default(env(\"PATH\"), \"y\") }}", &p), Ok(true));
    assert_eq!(tainted("{{ upper(trim(env(\"PATH\"))) }}", &p), Ok(true));
}

#[test]
#[allow(clippy::disallowed_methods)]
fn secret_lookup_is_tainted() {
    std::env::set_var("FORJAR_SECRET_TAINT_PROBE_1337", "v");
    let p = params(&[]);
    assert_eq!(tainted("{{ secrets.taint-probe-1337 }}", &p), Ok(true));
}

#[test]
fn param_holding_a_secret_is_tainted() {
    let p = params(&[("tok", "{{secrets.db}}"), ("plain", "x")]);
    assert_eq!(tainted("{{params.tok}}", &p), Ok(true));
    assert_eq!(tainted("{{ trim(params.tok) }}", &p), Ok(true));
    assert_eq!(tainted("{{params.plain}}", &p), Ok(false));
    let chain = params(&[("a", "{{params.b}}"), ("b", "ENC[age,YWJj]")]);
    assert_eq!(tainted("{{params.a}}", &chain), Ok(true));
}
