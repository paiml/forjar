//! FJ-SERVERLESS-001 W09: Lambda SDK adapter request builders & pinned OTel Collector layer.

use crate::core::types::neutral_types::FunctionSpec;
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, collections::BTreeMap, fmt};

pub const LIVE_SMOKE_ENV: &str = "FORJAR_AWS_LIVE_SMOKE";
pub const OTEL_CONFIG_URI_ENV: &str = "OPENTELEMETRY_COLLECTOR_CONFIG_URI";
pub const DEFAULT_OTEL_CONFIG_URI: &str = "/var/task/collector.yaml";
pub const MAX_LAMBDA_LAYERS: usize = 5;

/// Typed error for Lambda request construction, layer pinning, and API execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LambdaAdapterError {
    InvalidArch(String),
    InvalidRegion(String),
    UnpinnedLayer(String),
    InvalidRequest(String),
    ApiError(String),
}
type R<T> = Result<T, LambdaAdapterError>;

impl fmt::Display for LambdaAdapterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArch(a) => write!(f, "unsupported Lambda arch: '{a}'"),
            Self::InvalidRegion(r) => write!(f, "invalid commercial AWS region: '{r}'"),
            Self::UnpinnedLayer(l) => write!(f, "unpinned Lambda layer ARN: '{l}'"),
            Self::InvalidRequest(m) => write!(f, "invalid Lambda request: {m}"),
            Self::ApiError(m) => write!(f, "Lambda API error: {m}"),
        }
    }
}
impl std::error::Error for LambdaAdapterError {}

/// Pinned OpenTelemetry Collector Lambda extension layer metadata (commercial `aws` partition).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedCollectorLayer {
    pub region: String,
    pub arch: String,
    pub version: u32,
    pub layer_arn: String,
}

fn all_of(s: &str, pred: fn(&u8) -> bool) -> bool {
    !s.is_empty() && s.as_bytes().iter().all(pred)
}

fn is_positive_version(s: &str) -> bool {
    !s.starts_with('0') && all_of(s, u8::is_ascii_digit) && s.parse::<u32>().is_ok_and(|v| v > 0)
}

fn alias_name(a: &str) -> R<String> {
    let charset = all_of(a, |b| {
        b.is_ascii_alphanumeric() || matches!(*b, b'-' | b'_')
    });
    let ok = charset && a.len() <= 128 && !a.bytes().all(|b| b.is_ascii_digit());
    ok.then(|| a.into())
        .ok_or_else(|| LambdaAdapterError::InvalidRequest(format!("bad alias '{a}'")))
}

fn is_base64_sha256(s: &str) -> bool {
    s.len() == 44
        && s.ends_with('=')
        && s[..43]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
}

/// Validate a commercial AWS region identifier (e.g. `us-east-1`; rejects GovCloud/China).
pub fn validate_region(r: &str) -> R<()> {
    let p: Vec<&str> = r.split('-').collect();
    let commercial = p.len() == 3 && p[0] != "cn" && p[1] != "gov";
    let ok = commercial
        && r.len() <= 32
        && p[0].len() == 2
        && all_of(p[0], u8::is_ascii_lowercase)
        && all_of(p[1], u8::is_ascii_lowercase)
        && all_of(p[2], u8::is_ascii_digit);
    ok.then_some(())
        .ok_or_else(|| LambdaAdapterError::InvalidRegion(r.into()))
}

fn arn_parts_ok(p: &[&str], expected_region: Option<&str>) -> bool {
    let [arn, part, svc, reg, acct, kind, name, ver] = *p else {
        return false;
    };
    let reg_ok = validate_region(reg).is_ok() && expected_region.is_none_or(|e| e == reg);
    arn == "arn"
        && part == "aws"
        && svc == "lambda"
        && reg_ok
        && acct.len() == 12
        && all_of(acct, u8::is_ascii_digit)
        && kind == "layer"
        && !name.is_empty()
        && is_positive_version(ver)
}

/// Reject empty, unversioned, `:latest`/`$LATEST`, or `:+1` Lambda layer ARNs (shape A02).
pub fn validate_pinned_layer_arn(arn: &str) -> R<()> {
    let p: Vec<&str> = arn.split(':').collect();
    let ok = !arn.chars().any(char::is_whitespace) && arn_parts_ok(&p, None);
    ok.then_some(())
        .ok_or_else(|| LambdaAdapterError::UnpinnedLayer(arn.into()))
}

/// Resolve the pinned ADOT OpenTelemetry Collector layer for a commercial `region` and `arch`.
pub fn pinned_otel_collector_layer(region: &str, arch: &str) -> R<PinnedCollectorLayer> {
    validate_region(region)?;
    let slug = match arch {
        "x86_64" => "amd64",
        "arm64" => "arm64",
        other => return Err(LambdaAdapterError::InvalidArch(other.into())),
    };
    let layer_arn = format!(
        "arn:aws:lambda:{region}:901920570463:layer:aws-otel-collector-{slug}-ver-0-102-1:1"
    );
    validate_pinned_layer_arn(&layer_arn)?;
    Ok(PinnedCollectorLayer {
        region: region.into(),
        arch: arch.into(),
        version: 1,
        layer_arn,
    })
}

fn req(val: &str, f: &str) -> R<String> {
    let t = val.trim();
    let ok = !t.is_empty() && t == val && !val.chars().any(char::is_control);
    ok.then(|| val.into())
        .ok_or_else(|| LambdaAdapterError::InvalidRequest(format!("invalid {f}")))
}

fn arch_ok(a: &str) -> R<&str> {
    match a {
        "x86_64" | "arm64" => Ok(a),
        o => Err(LambdaAdapterError::InvalidArch(o.into())),
    }
}

/// AWS Lambda `Code` S3 artifact location wire object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
pub struct LambdaCode {
    pub s3_bucket: String,
    pub s3_key: String,
}

/// AWS Lambda `Environment` wire object (`{"Variables": {...}}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
pub struct LambdaEnvironment {
    pub variables: BTreeMap<String, String>,
}

/// AWS Lambda `TracingConfig` wire object (`{"Mode": "Active"|"PassThrough"}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
pub struct LambdaTracingConfig {
    pub mode: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
pub struct CreateFunctionRequest {
    #[serde(skip)]
    pub region: String,
    pub function_name: String,
    pub runtime: String,
    pub handler: String,
    pub role: String,
    pub code: LambdaCode,
    pub architectures: Vec<String>,
    pub memory_size: u32,
    pub timeout: u32,
    pub tracing_config: LambdaTracingConfig,
    pub layers: Vec<String>,
    pub environment: LambdaEnvironment,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
pub struct UpdateFunctionCodeRequest {
    pub function_name: String,
    pub s3_bucket: String,
    pub s3_key: String,
    pub architectures: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
pub struct PublishVersionRequest {
    pub function_name: String,
    pub code_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
pub struct UpsertAliasRequest {
    pub function_name: String,
    pub name: String,
    pub function_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
pub struct PutFunctionUrlRequest {
    pub function_name: String,
    pub qualifier: String,
    pub auth_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LambdaRequest {
    CreateFunction(CreateFunctionRequest),
    UpdateFunctionCode(UpdateFunctionCodeRequest),
    PublishVersion(PublishVersionRequest),
    UpsertAlias(UpsertAliasRequest),
    PutFunctionUrl(PutFunctionUrlRequest),
}

fn validate_layer_for_region(arn: &str, region: &str) -> R<()> {
    let p: Vec<&str> = arn.split(':').collect();
    if arn.chars().any(char::is_whitespace) || !arn_parts_ok(&p, Some(region)) {
        return Err(LambdaAdapterError::UnpinnedLayer(arn.into()));
    }
    Ok(())
}

fn layer_base(arn: &str) -> &str {
    arn.rsplit_once(':').map_or(arn, |(base, _)| base)
}

fn collect_layers(region: &str, arch: &str, col: Option<&str>, ex: &[String]) -> R<Vec<String>> {
    let mut layers: Vec<String> = Vec::with_capacity(ex.len() + 1);
    for arn in ex {
        validate_layer_for_region(arn, region)?;
        if layers.iter().any(|l| layer_base(l) == layer_base(arn)) {
            return Err(LambdaAdapterError::InvalidRequest(format!(
                "duplicate layer '{arn}'"
            )));
        }
        layers.push(arn.clone());
    }
    match col {
        Some("sidecar") => {
            let pin = pinned_otel_collector_layer(region, arch)?;
            if layers
                .iter()
                .any(|l| l.contains(":layer:aws-otel-collector-") && l != &pin.layer_arn)
            {
                return Err(LambdaAdapterError::InvalidRequest(
                    "conflicting OTel collector layer".into(),
                ));
            }
            if !layers.contains(&pin.layer_arn) {
                layers.push(pin.layer_arn);
            }
        }
        None | Some("none") => {}
        Some(o) => {
            return Err(LambdaAdapterError::InvalidRequest(format!(
                "bad collector '{o}'"
            )))
        }
    }
    if layers.len() > MAX_LAMBDA_LAYERS {
        return Err(LambdaAdapterError::InvalidRequest(
            "exceeds 5 Lambda layers".into(),
        ));
    }
    Ok(layers)
}

/// Pure builder for [`CreateFunctionRequest`], injecting the pinned collector when `sidecar`.
pub fn build_create_function(
    s: &FunctionSpec,
    region: &str,
    role: &str,
    code: LambdaCode,
    extra_layers: &[String],
) -> R<CreateFunctionRequest> {
    let function_name = req(s.fn_name.as_deref().unwrap_or(""), "fn_name")?;
    let role = req(role, "role_arn")?;
    let code = LambdaCode {
        s3_bucket: req(&code.s3_bucket, "s3_bucket")?,
        s3_key: req(&code.s3_key, "s3_key")?,
    };
    validate_region(region)?;
    let arch = arch_ok(s.fn_arch.as_deref().unwrap_or("x86_64"))?;
    let layers = collect_layers(region, arch, s.fn_collector.as_deref(), extra_layers)?;
    let mut variables = s.fn_env.clone();
    if s.fn_collector.as_deref() == Some("sidecar") {
        variables
            .entry(OTEL_CONFIG_URI_ENV.into())
            .or_insert_with(|| DEFAULT_OTEL_CONFIG_URI.into());
    }
    let mode = ["PassThrough", "Active"][usize::from(s.fn_tracing.unwrap_or(true))].into();
    Ok(CreateFunctionRequest {
        region: region.into(),
        function_name,
        runtime: "provided.al2023".into(),
        handler: "bootstrap".into(),
        role,
        code,
        architectures: vec![arch.into()],
        memory_size: s.fn_memory_mb.unwrap_or(256),
        timeout: s.fn_timeout_s.unwrap_or(5),
        tracing_config: LambdaTracingConfig { mode },
        layers,
        environment: LambdaEnvironment { variables },
    })
}

pub fn build_update_function_code(
    n: &str,
    a: &str,
    code: LambdaCode,
) -> R<UpdateFunctionCodeRequest> {
    Ok(UpdateFunctionCodeRequest {
        function_name: req(n, "function_name")?,
        s3_bucket: req(&code.s3_bucket, "s3_bucket")?,
        s3_key: req(&code.s3_key, "s3_key")?,
        architectures: vec![arch_ok(a)?.into()],
    })
}

pub fn build_publish_version(n: &str, sha: &str) -> R<PublishVersionRequest> {
    if !is_base64_sha256(sha) {
        return Err(LambdaAdapterError::InvalidRequest(
            "code_sha256 must be 44-char base64".into(),
        ));
    }
    Ok(PublishVersionRequest {
        function_name: req(n, "function_name")?,
        code_sha256: sha.into(),
    })
}

pub fn build_upsert_alias(n: &str, alias: &str, ver: &str) -> R<UpsertAliasRequest> {
    if !is_positive_version(ver) {
        return Err(LambdaAdapterError::InvalidRequest(format!(
            "bad version '{ver}'"
        )));
    }
    Ok(UpsertAliasRequest {
        function_name: req(n, "function_name")?,
        name: alias_name(alias)?,
        function_version: ver.into(),
    })
}

pub fn build_put_function_url(s: &FunctionSpec) -> R<PutFunctionUrlRequest> {
    let function_name = req(s.fn_name.as_deref().unwrap_or(""), "fn_name")?;
    let qualifier = alias_name(s.fn_release_channel.as_deref().unwrap_or(""))?;
    let pub_ = s.fn_endpoint.as_ref().and_then(|e| e.public) == Some(true);
    let auth_type = if pub_ { "NONE" } else { "AWS_IAM" }.into();
    Ok(PutFunctionUrlRequest {
        function_name,
        qualifier,
        auth_type,
    })
}

/// Hermetic AWS Lambda API seam implemented by SDK adapters and deterministic fakes.
pub trait LambdaApi {
    fn execute(&self, req: &LambdaRequest) -> R<String>;
}

/// Deterministic in-memory [`LambdaApi`] fake with call recording and fault injection.
#[derive(Debug, Default)]
pub struct FakeLambdaApi {
    pub calls: RefCell<Vec<LambdaRequest>>,
    next_version: RefCell<u32>,
    pub fail_op: RefCell<Option<String>>,
}

impl LambdaApi for FakeLambdaApi {
    fn execute(&self, req: &LambdaRequest) -> R<String> {
        use LambdaRequest as Q;
        const P: &str = "arn:aws:lambda:us-east-1:000000000000:function";
        let op = match req {
            Q::CreateFunction(_) => "create",
            Q::UpdateFunctionCode(_) => "update",
            Q::PublishVersion(_) => "publish",
            Q::UpsertAlias(_) => "alias",
            Q::PutFunctionUrl(_) => "url",
        };
        if self.fail_op.borrow().as_deref() == Some(op) {
            return Err(LambdaAdapterError::ApiError(format!("fault on {op}")));
        }
        let out = match req {
            Q::CreateFunction(r) => format!("{P}:{}", r.function_name),
            Q::UpdateFunctionCode(r) => format!("s3://{}/{}", r.s3_bucket, r.s3_key),
            Q::PublishVersion(_) => {
                let mut v = self.next_version.borrow_mut();
                *v += 1;
                v.to_string()
            }
            Q::UpsertAlias(r) => format!("{P}:{}:{}", r.function_name, r.name),
            Q::PutFunctionUrl(r) => {
                format!("https://{}.lambda-url.us-east-1.on.aws/", r.function_name)
            }
        };
        self.calls.borrow_mut().push(req.clone());
        Ok(out)
    }
}

/// Typed Lambda SDK adapter wrapping any [`LambdaApi`] implementation.
#[derive(Debug)]
pub struct SdkLambdaAdapter<A: LambdaApi> {
    api: A,
    region: String,
}

impl<A: LambdaApi> SdkLambdaAdapter<A> {
    pub fn new(api: A, region: &str) -> R<Self> {
        validate_region(region)?;
        Ok(Self {
            api,
            region: region.into(),
        })
    }
    pub fn region(&self) -> &str {
        &self.region
    }
    pub fn api(&self) -> &A {
        &self.api
    }
    pub fn execute(&self, req: &LambdaRequest) -> R<String> {
        if let LambdaRequest::CreateFunction(cr) = req {
            if cr.region != self.region {
                return Err(LambdaAdapterError::InvalidRegion(cr.region.clone()));
            }
            for arn in &cr.layers {
                validate_layer_for_region(arn, &self.region)?;
            }
        }
        self.api.execute(req)
    }
}

/// Pure helper evaluating whether live smoke flag value enables live AWS tests.
pub fn live_smoke_flag(val: Option<&str>) -> bool {
    val == Some("1")
}

/// Returns true only when `FORJAR_AWS_LIVE_SMOKE=1` is explicitly set.
pub fn live_smoke_enabled() -> bool {
    live_smoke_flag(std::env::var(LIVE_SMOKE_ENV).ok().as_deref())
}

#[cfg(test)]
#[path = "aws_lambda_adapter_tests.rs"]
mod tests;
