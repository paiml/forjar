//! #1337: where a resource's resolved values can come from a secret.
//!
//! Every surface that prints or writes a RESOLVED resource (plan diff,
//! `apply --preview`, `show`, `explain`, `codegen`, run transcripts, the
//! destroy log, persisted outputs) asks this one question before it does.
//! The answer is read off the UNRESOLVED declaration plus the params it
//! reaches, so it needs no secret provider, no identity file and no
//! environment read: asking cannot itself touch a secret.
//!
//! It is deliberately a superset of what the resolver resolves. Whitespace
//! inside `{{ }}` is ignored (the resolver trims the key and the function
//! name), `secrets.` and `env(` count anywhere in an expression (inside
//! `default(...)`, `trim(...)`, at any depth), and every `params.NAME` an
//! expression names is followed into its value, function arguments included.
//! Withholding a value the resolver would have left literal costs a diff line;
//! printing one it resolves costs a credential.

use crate::core::types::{yaml_value_to_string, Resource};
use std::collections::HashMap;

/// How many param-to-param hops are followed. The resolver does not re-scan a
/// substituted value, so one hop is exact; the rest is margin.
const PARAM_DEPTH: u8 = 4;

/// The kinds of secret a resource's templates can resolve.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SecretSources {
    /// A `{{ secrets.KEY }}` lookup through the configured provider.
    pub secret_ref: bool,
    /// An `env(...)` call, which reads the process environment.
    pub env: bool,
    /// An `ENC[age,...]` marker, in the resource or in a param it reaches;
    /// the resolver decrypts it after substitution.
    pub ciphertext: bool,
}

impl SecretSources {
    /// True when any resolved value may be a secret.
    pub fn any(self) -> bool {
        self.secret_ref || self.env || self.ciphertext
    }

    /// Sources a transcript redactor cannot name by key: `collect_secret_values`
    /// re-derives `secrets.*` values, but an `env()` value or a decrypted
    /// marker has no key to look up, so the only safe transcript is none.
    pub fn unnameable(self) -> bool {
        self.env || self.ciphertext
    }
}

/// The secret sources of every string field of `resource`.
pub fn secret_sources(
    resource: &Resource,
    params: &HashMap<String, serde_yaml_ng::Value>,
) -> SecretSources {
    let mut found = SecretSources::default();
    if let Ok(value) = serde_yaml_ng::to_value(resource) {
        walk_strings(&value, &mut |text| {
            scan_text(text, params, PARAM_DEPTH, &mut found);
        });
    }
    found
}

/// `resource.sensitive`, or any secret source: the one predicate every output
/// surface uses to decide whether a resolved resource may be shown.
pub fn is_secret_bearing(
    resource: &Resource,
    params: &HashMap<String, serde_yaml_ng::Value>,
) -> bool {
    resource.sensitive || secret_sources(resource, params).any()
}

/// The secret sources of one template string.
pub fn text_secret_sources(
    text: &str,
    params: &HashMap<String, serde_yaml_ng::Value>,
) -> SecretSources {
    let mut found = SecretSources::default();
    scan_text(text, params, PARAM_DEPTH, &mut found);
    found
}

/// Every string in a YAML value: scalars, sequence items, mapping keys and values.
pub(crate) fn walk_strings(value: &serde_yaml_ng::Value, f: &mut dyn FnMut(&str)) {
    use serde_yaml_ng::Value;
    match value {
        Value::String(s) => f(s),
        Value::Sequence(items) => items.iter().for_each(|v| walk_strings(v, f)),
        Value::Mapping(map) => map.iter().for_each(|(k, v)| {
            walk_strings(k, f);
            walk_strings(v, f);
        }),
        Value::Tagged(tagged) => walk_strings(&tagged.value, f),
        _ => {}
    }
}

fn scan_text(
    text: &str,
    params: &HashMap<String, serde_yaml_ng::Value>,
    depth: u8,
    found: &mut SecretSources,
) {
    if text.contains("ENC[") {
        found.ciphertext = true;
    }
    let mut rest = text;
    while let Some(open) = rest.find("{{") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("}}") else { break };
        // Whitespace is not significant inside a template expression.
        let expr: String = after[..close]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        scan_expr(&expr, params, depth, found);
        rest = &after[close + 2..];
    }
}

fn scan_expr(
    expr: &str,
    params: &HashMap<String, serde_yaml_ng::Value>,
    depth: u8,
    found: &mut SecretSources,
) {
    if expr.contains("secrets.") {
        found.secret_ref = true;
    }
    if expr.contains("env(") {
        found.env = true;
    }
    if depth == 0 {
        return;
    }
    // `{{data.NAME}}` reads the param `__data__NAME` the data pass injected.
    for (prefix, stored_as) in [("params.", ""), ("data.", "__data__")] {
        for (at, _) in expr.match_indices(prefix) {
            let name: String = expr[at + prefix.len()..]
                .chars()
                .take_while(|c| !matches!(c, '(' | ')' | ',' | '"' | '\'' | '{' | '}'))
                .collect();
            if let Some(value) = params.get(&format!("{stored_as}{name}")) {
                scan_text(&yaml_value_to_string(value), params, depth - 1, found);
            }
        }
    }
}

/// The resource a DISPLAY surface (`show`, `explain`, the MCP show tool) may
/// print: resolved when nothing in it can resolve a secret, the declaration
/// as written otherwise. A secret-bearing resource is shown with its
/// `{{secrets.*}}`, `env(...)` and `ENC[...]` spelled out, never resolved.
///
/// Two guards: [`is_secret_bearing`] before resolving, and the resolver's own
/// taint after it, so a route the scanner misses still falls back to raw.
pub fn resolve_for_display(
    resource: &Resource,
    params: &HashMap<String, serde_yaml_ng::Value>,
    machines: &indexmap::IndexMap<String, crate::core::types::Machine>,
) -> Result<(Resource, bool), String> {
    if is_secret_bearing(resource, params) {
        return Ok((resource.clone(), true));
    }
    let prior = super::template::take_resolution_taint();
    let resolved = super::resource::resolve_resource_templates(resource, params, machines);
    let tainted = super::template::take_resolution_taint();
    if prior {
        // Hand the caller back the taint it had accumulated before this call.
        super::template::mark_resolution_taint();
    }
    if tainted {
        return Ok((resource.clone(), true));
    }
    Ok((resolved?, false))
}
