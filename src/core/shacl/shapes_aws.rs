//! AWS SHACL shapes A01–A03, A06 + Stage 1 Cargo metadata & deploy lint
//! (FJ-SERVERLESS-001 §3.4, §6.2, §6.3, W12c).

use std::fmt;

use crate::core::error::ForjarError;

use super::{Constraint as C, Path, Shape, Term, XSD_BOOLEAN, XSD_STRING};

pub const AWS_NS: &str = "https://paiml.com/ns/aws#";

pub const A01_IRI: &str = "https://paiml.com/ns/aws#A01_LambdaAliasImmutable";
pub const A02_IRI: &str = "https://paiml.com/ns/aws#A02_IamNoWildcard";
pub const A03_IRI: &str = "https://paiml.com/ns/aws#A03_SqsEncryptedAndRedrive";
pub const A06_IRI: &str = "https://paiml.com/ns/aws#A06_LambdaUrlBoundedConcurrency";

const XRAY_PUT_SEGMENTS: &str = "xray:PutTraceSegments";
const XRAY_PUT_TELEMETRY: &str = "xray:PutTelemetryRecords";

fn aws(local: &str) -> String {
    format!("{AWS_NS}{local}")
}

fn prop(local: &str, cs: Vec<C>) -> C {
    C::Property(Path::Pred(aws(local)), cs)
}

fn str_lit(v: &str) -> Term {
    Term::lit(v, XSD_STRING)
}

fn shape(iri: &str, cls: &str, msg: &str, cs: Vec<C>) -> Shape {
    Shape {
        iri: iri.into(),
        target_class: aws(cls),
        message: msg.into(),
        constraints: cs,
    }
}

/// A01: Every `aws:LambdaFunction` has `aws:aliasName` and `aws:publishVersion` `true`
/// (alias-last immutable release).
pub fn shape_a01() -> Shape {
    let pub_true = vec![C::MinCount(1), C::HasValue(Term::lit("true", XSD_BOOLEAN))];
    let cs = vec![
        prop("aliasName", vec![C::MinCount(1)]),
        prop("publishVersion", pub_true),
    ];
    let msg = "A01: LambdaFunction requires aws:aliasName and aws:publishVersion true";
    shape(A01_IRI, "LambdaFunction", msg, cs)
}

/// A02: Every `aws:IamPolicyStatement` rejects wildcard `aws:action` and `aws:resource`,
/// except the two X-Ray write actions AWS accepts only on `*`.
pub fn shape_a02() -> Shape {
    let no_star = || vec![C::MinCount(1), C::Pattern("^[^*]+$".into())];
    let exact = vec![prop("action", no_star()), prop("resource", no_star())];
    let xray_acts = vec![str_lit(XRAY_PUT_SEGMENTS), str_lit(XRAY_PUT_TELEMETRY)];
    let xray_ok = vec![
        prop("action", vec![C::MinCount(1), C::In(xray_acts)]),
        prop("resource", vec![C::MinCount(1), C::HasValue(str_lit("*"))]),
    ];
    let msg = "A02: IamPolicyStatement forbids wildcard aws:action and aws:resource";
    shape(
        A02_IRI,
        "IamPolicyStatement",
        msg,
        vec![C::Or(vec![exact, xray_ok])],
    )
}

/// A03: Every `aws:SqsQueue` has `aws:kmsMasterKeyId` and `aws:redrivePolicy`.
pub fn shape_a03() -> Shape {
    let cs = vec![
        prop("kmsMasterKeyId", vec![C::MinCount(1)]),
        prop("redrivePolicy", vec![C::MinCount(1)]),
    ];
    let msg = "A03: SqsQueue requires aws:kmsMasterKeyId and aws:redrivePolicy";
    shape(A03_IRI, "SqsQueue", msg, cs)
}

/// A06: Every `aws:LambdaFunctionUrl` with `authType: NONE` has
/// `aws:reservedConcurrentExecutions` >= 1.
pub fn shape_a06() -> Shape {
    let iam = vec![prop(
        "authType",
        vec![C::MinCount(1), C::HasValue(str_lit("AWS_IAM"))],
    )];
    let cap = vec![prop(
        "reservedConcurrentExecutions",
        vec![C::MinCount(1), C::MinInclusive(1)],
    )];
    let msg =
        "A06: LambdaFunctionUrl with authType NONE requires aws:reservedConcurrentExecutions >= 1";
    shape(
        A06_IRI,
        "LambdaFunctionUrl",
        msg,
        vec![C::Or(vec![iam, cap])],
    )
}

/// Return all 4 AWS SHACL shapes for W12c (A01, A02, A03, A06).
pub fn aws_shapes_a01_a03_a06() -> Vec<Shape> {
    vec![shape_a01(), shape_a02(), shape_a03(), shape_a06()]
}

/// Stage 1 validation errors for AWS serverless checks (FJ-SERVERLESS-001 §6.2, §6.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage1Error {
    /// `[package.metadata.lambda]` disagrees with declared forjar YAML.
    MetadataDisagreement {
        key: String,
        forjar_val: String,
        cargo_val: String,
    },
    /// `Cargo.toml` could not be parsed as valid TOML.
    InvalidCargoToml(String),
    /// Makefile or CI workflow invokes `cargo lambda deploy`.
    ForbiddenCargoLambdaDeploy { line: usize },
}

impl fmt::Display for Stage1Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MetadataDisagreement {
                key,
                forjar_val,
                cargo_val,
            } => write!(
                f,
                "stage 1 metadata disagreement on '{key}': forjar YAML='{forjar_val}', \
                 Cargo.toml [package.metadata.lambda]='{cargo_val}'"
            ),
            Self::InvalidCargoToml(msg) => write!(f, "stage 1 invalid Cargo.toml: {msg}"),
            Self::ForbiddenCargoLambdaDeploy { line } => {
                write!(f, "stage 1 forbidden 'cargo lambda deploy' at line {line}")
            }
        }
    }
}

impl std::error::Error for Stage1Error {}

impl From<Stage1Error> for ForjarError {
    fn from(err: Stage1Error) -> Self {
        ForjarError::validation(err.to_string())
    }
}

/// Declared forjar YAML function settings compared against `[package.metadata.lambda]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ForjarLambdaConfig {
    pub memory: Option<u32>,
    pub timeout: Option<u32>,
    pub arch: Option<String>,
}

fn toml_scalar_str(v: &toml::Value) -> String {
    match v {
        toml::Value::String(s) => s.clone(),
        toml::Value::Integer(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn check_metadata_key(
    meta: &toml::map::Map<String, toml::Value>,
    key: &str,
    forjar_val: Option<String>,
) -> Result<(), Stage1Error> {
    let (Some(expected), Some(raw)) = (forjar_val, meta.get(key)) else {
        return Ok(());
    };
    let actual = toml_scalar_str(raw);
    if actual != expected {
        return Err(Stage1Error::MetadataDisagreement {
            key: key.into(),
            forjar_val: expected,
            cargo_val: actual,
        });
    }
    Ok(())
}

/// Compare `[package.metadata.lambda]` keys (`memory`, `timeout`, `arch`) in `cargo_toml`
/// against declared forjar YAML values (FJ-SERVERLESS-001 §6.2).
///
/// Passes when `[package.metadata.lambda]` is absent or agrees on every overlapping key.
/// Fails loudly with [`Stage1Error::MetadataDisagreement`] naming both values on mismatch.
pub fn check_cargo_lambda_metadata_agreement(
    cargo_toml: &str,
    declared: &ForjarLambdaConfig,
) -> Result<(), Stage1Error> {
    let doc: toml::Table = cargo_toml
        .parse()
        .map_err(|e: toml::de::Error| Stage1Error::InvalidCargoToml(e.to_string()))?;
    let Some(meta) = doc
        .get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("lambda"))
        .and_then(toml::Value::as_table)
    else {
        return Ok(());
    };
    check_metadata_key(meta, "memory", declared.memory.map(|v| v.to_string()))?;
    check_metadata_key(meta, "timeout", declared.timeout.map(|v| v.to_string()))?;
    check_metadata_key(meta, "arch", declared.arch.clone())?;
    Ok(())
}

fn line_invokes_cargo_lambda_deploy(code: &str) -> bool {
    let tokens: Vec<&str> = code
        .split_whitespace()
        .map(|t| t.trim_start_matches(['@', '-', '+']))
        .collect();
    let subcmd = tokens
        .windows(3)
        .any(|w| w == ["cargo", "lambda", "deploy"]);
    let bin = tokens.windows(2).any(|w| w == ["cargo-lambda", "deploy"]);
    subcmd || bin
}

/// Scan Makefile or CI workflow text and reject any non-comment `cargo lambda deploy`
/// or `cargo-lambda deploy` invocation (FJ-SERVERLESS-001 §6.3).
pub fn lint_no_cargo_lambda_deploy(text: &str) -> Result<(), Stage1Error> {
    for (idx, raw) in text.lines().enumerate() {
        let code = raw.split('#').next().unwrap_or("");
        if line_invokes_cargo_lambda_deploy(code) {
            return Err(Stage1Error::ForbiddenCargoLambdaDeploy { line: idx + 1 });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::ErrorClass;
    use crate::core::shacl::{validate, Graph, RDF_TYPE, XSD_INTEGER};

    fn term(raw: &str) -> Term {
        if let Some(cls) = raw.strip_prefix('@') {
            Term::Iri(aws(cls))
        } else if raw == "true" || raw == "false" {
            Term::lit(raw, XSD_BOOLEAN)
        } else if raw.parse::<i64>().is_ok() {
            Term::lit(raw, XSD_INTEGER)
        } else {
            Term::lit(raw, XSD_STRING)
        }
    }

    fn graph(spec: &str) -> Graph {
        let mut g = Graph::default();
        for line in spec.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let mut it = line.split_whitespace();
            let (s, p, o) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
            let pred = if p == "a" { RDF_TYPE.into() } else { aws(p) };
            g.add(s, &pred, term(o));
        }
        g
    }

    fn assert_only(spec: &str, iri: &str, id: &str) {
        let vs = validate(&graph(spec), &aws_shapes_a01_a03_a06());
        assert!(!vs.is_empty(), "expected {id} violation");
        assert!(vs.iter().all(|v| v.shape == iri), "got {vs:?}");
        assert!(vs.iter().all(|v| v.message.contains(id)), "got {vs:?}");
    }

    #[test]
    fn valid_graph_satisfies_all_aws_shapes() {
        let g = graph(
            "u:fn a @LambdaFunction\n u:fn aliasName live\n u:fn publishVersion true
             u:s1 a @IamPolicyStatement\n u:s1 action sqs:SendMessage\n u:s1 resource arn:aws:sqs:us-east-1:1:q
             u:s2 a @IamPolicyStatement\n u:s2 action xray:PutTraceSegments\n u:s2 resource *
             u:q a @SqsQueue\n u:q kmsMasterKeyId alias/aws/sqs\n u:q redrivePolicy dlq-arn
             u:u1 a @LambdaFunctionUrl\n u:u1 authType NONE\n u:u1 reservedConcurrentExecutions 10
             u:u2 a @LambdaFunctionUrl\n u:u2 authType AWS_IAM",
        );
        let vs = validate(&g, &aws_shapes_a01_a03_a06());
        assert!(vs.is_empty(), "expected no violations, got {vs:?}");
    }

    #[test]
    fn bad_a01_lambda_missing_alias_or_publish() {
        let s = "u:fn a @LambdaFunction\nu:fn publishVersion false";
        assert_only(s, A01_IRI, "A01");
    }

    #[test]
    fn bad_a02_iam_wildcard_action_and_resource() {
        let s1 =
            "u:s1 a @IamPolicyStatement\nu:s1 action *\nu:s1 resource arn:aws:sqs:us-east-1:1:q";
        let s2 = "u:s2 a @IamPolicyStatement\nu:s2 action sqs:SendMessage\nu:s2 resource *";
        assert_only(s1, A02_IRI, "A02");
        assert_only(s2, A02_IRI, "A02");
    }

    #[test]
    fn bad_a03_sqs_missing_kms_or_redrive() {
        let s = "u:q a @SqsQueue\nu:q kmsMasterKeyId alias/aws/sqs";
        assert_only(s, A03_IRI, "A03");
    }

    #[test]
    fn bad_a06_public_url_without_concurrency_bound() {
        let s1 = "u:u a @LambdaFunctionUrl\nu:u authType NONE";
        let s2 = "u:u a @LambdaFunctionUrl\nu:u authType NONE\nu:u reservedConcurrentExecutions 0";
        assert_only(s1, A06_IRI, "A06");
        assert_only(s2, A06_IRI, "A06");
    }

    #[test]
    fn cargo_metadata_absent_or_matching_passes() {
        let cfg = ForjarLambdaConfig {
            memory: Some(256),
            timeout: Some(5),
            arch: Some("x86_64".into()),
        };
        let absent = "[package]\nname = \"receiver\"\nversion = \"0.1.0\"\n";
        assert!(check_cargo_lambda_metadata_agreement(absent, &cfg).is_ok());

        let ok = "[package]\nname = \"r\"\n[package.metadata.lambda]\nmemory = 256\ntimeout = 5\narch = \"x86_64\"\n";
        assert!(check_cargo_lambda_metadata_agreement(ok, &cfg).is_ok());
        // None forjar values ignore overlapping Cargo metadata keys.
        assert!(check_cargo_lambda_metadata_agreement(ok, &ForjarLambdaConfig::default()).is_ok());
        // Non-string/integer scalar in Cargo metadata still formats cleanly on mismatch.
        let bad_bool = "[package]\nname = \"r\"\n[package.metadata.lambda]\nmemory = true\n";
        assert!(matches!(
            check_cargo_lambda_metadata_agreement(bad_bool, &cfg),
            Err(Stage1Error::MetadataDisagreement { ref cargo_val, .. }) if cargo_val == "true"
        ));
    }

    #[test]
    fn cargo_metadata_disagreement_names_both_values() {
        let cfg = ForjarLambdaConfig {
            memory: Some(256),
            timeout: Some(5),
            arch: Some("x86_64".into()),
        };
        let bad_mem = "[package]\nname = \"r\"\n[package.metadata.lambda]\nmemory = 512\n";
        let err = check_cargo_lambda_metadata_agreement(bad_mem, &cfg).unwrap_err();
        let exp = Stage1Error::MetadataDisagreement {
            key: "memory".into(),
            forjar_val: "256".into(),
            cargo_val: "512".into(),
        };
        assert_eq!(err, exp);
        let msg = err.to_string();
        assert!(msg.contains("256") && msg.contains("512"), "msg: {msg}");

        let bad_t = "[package]\nname = \"r\"\n[package.metadata.lambda]\ntimeout = 30\n";
        let err = check_cargo_lambda_metadata_agreement(bad_t, &cfg).unwrap_err();
        assert_eq!(
            err,
            Stage1Error::MetadataDisagreement {
                key: "timeout".into(),
                forjar_val: "5".into(),
                cargo_val: "30".into(),
            }
        );
        let fe: ForjarError = err.into();
        assert_eq!(fe.class(), ErrorClass::Validation);
    }

    #[test]
    fn cargo_metadata_invalid_toml_fails_loudly() {
        let cfg = ForjarLambdaConfig::default();
        let err = check_cargo_lambda_metadata_agreement("not = [valid", &cfg).unwrap_err();
        assert!(matches!(err, Stage1Error::InvalidCargoToml(_)));
        assert!(err.to_string().contains("invalid Cargo.toml"));
    }

    #[test]
    fn lint_cargo_lambda_deploy_ignores_comments_and_catches_active() {
        let clean = "# never run cargo lambda deploy\nbuild:\n\tcargo zigbuild --release\n";
        assert!(lint_no_cargo_lambda_deploy(clean).is_ok());

        let bad_make = "deploy:\n\t@cargo lambda deploy --release\n";
        let err = lint_no_cargo_lambda_deploy(bad_make).unwrap_err();
        assert_eq!(err, Stage1Error::ForbiddenCargoLambdaDeploy { line: 2 });
        assert!(err.to_string().contains("line 2"));

        let bad_ci = "steps:\n  - name: ship\n    run: cargo-lambda deploy\n";
        let err = lint_no_cargo_lambda_deploy(bad_ci).unwrap_err();
        assert_eq!(err, Stage1Error::ForbiddenCargoLambdaDeploy { line: 3 });
        let fe: ForjarError = err.into();
        assert_eq!(fe.class(), ErrorClass::Validation);
    }
}
