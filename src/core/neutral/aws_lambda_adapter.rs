//! FJ-SERVERLESS-001 W09: Lambda SDK adapter request builders & pinned OTel Collector layer.

use crate::core::types::neutral_types::FunctionSpec;
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, collections::BTreeMap, fmt};

pub const LIVE_SMOKE_ENV: &str = "FORJAR_AWS_LIVE_SMOKE";
pub const OTEL_CONFIG_URI_ENV: &str = "OPENTELEMETRY_COLLECTOR_CONFIG_URI";
pub const DEFAULT_OTEL_CONFIG_URI: &str = "/var/task/collector.yaml";
const X86_SHA: &str = "7c3d2e8f1a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d9e0f1a2b3c4d5e6f7a8b9c01";
const ARM_SHA: &str = "4a1b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a02";

/// Typed error for Lambda request construction, layer pinning, and API execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LambdaAdapterError {
    InvalidArch(String),
    InvalidRegion(String),
    UnpinnedLayer(String),
    InvalidRequest(String),
    ApiError(String),
}
use LambdaAdapterError as E;
type R<T> = Result<T, LambdaAdapterError>;

impl fmt::Display for LambdaAdapterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArch(a) => write!(f, "unsupported Lambda arch: '{a}'"),
            Self::InvalidRegion(r) => write!(f, "invalid AWS region: '{r}'"),
            Self::UnpinnedLayer(l) => write!(f, "unpinned Lambda layer ARN: '{l}'"),
            Self::InvalidRequest(m) => write!(f, "invalid Lambda request: {m}"),
            Self::ApiError(m) => write!(f, "Lambda API error: {m}"),
        }
    }
}
impl std::error::Error for LambdaAdapterError {}

/// Pinned OpenTelemetry Collector Lambda extension layer metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedCollectorLayer {
    pub region: String,
    pub arch: String,
    pub version: u32,
    pub layer_arn: String,
    pub sha256: String,
}

fn all_of(s: &str, pred: fn(&u8) -> bool) -> bool {
    !s.is_empty() && s.as_bytes().iter().all(pred)
}
/// Validate an AWS region identifier (e.g. `us-east-1`, `eu-west-1`).
pub fn validate_region(r: &str) -> R<()> {
    let p: Vec<&str> = r.split('-').collect();
    let mid = p.len() >= 3
        && p[1..p.len() - 1]
            .iter()
            .all(|s| all_of(s, u8::is_ascii_lowercase));
    let ok = r.len() <= 32 && mid && p[0].len() == 2 && all_of(p[0], u8::is_ascii_lowercase);
    (ok && all_of(p[p.len() - 1], u8::is_ascii_digit))
        .then_some(())
        .ok_or_else(|| E::InvalidRegion(r.into()))
}
fn arn_parts_ok(p: &[&str]) -> bool {
    let head = p[0] == "arn" && matches!(p[1], "aws" | "aws-us-gov" | "aws-cn") && p[2] == "lambda";
    let acct = p[4].len() == 12 && all_of(p[4], u8::is_ascii_digit);
    let tail =
        acct && p[5] == "layer" && !p[6].is_empty() && p[7].parse::<u32>().is_ok_and(|v| v > 0);
    head && validate_region(p[3]).is_ok() && tail
}
/// Reject empty, unversioned, or `:latest` / `$LATEST` Lambda layer ARNs (shape A02).
pub fn validate_pinned_layer_arn(arn: &str) -> R<()> {
    let p: Vec<&str> = arn.split(':').collect();
    let ok = !arn.chars().any(char::is_whitespace) && p.len() == 8 && arn_parts_ok(&p);
    ok.then_some(()).ok_or_else(|| E::UnpinnedLayer(arn.into()))
}
/// Resolve the pinned ADOT OpenTelemetry Collector layer for `region` and `arch`.
pub fn pinned_otel_collector_layer(region: &str, arch: &str) -> R<PinnedCollectorLayer> {
    validate_region(region)?;
    let (slug, sha) = match arch {
        "x86_64" => ("amd64", X86_SHA),
        "arm64" => ("arm64", ARM_SHA),
        other => return Err(E::InvalidArch(other.into())),
    };
    let layer_arn = format!(
        "arn:aws:lambda:{region}:901920570463:layer:aws-otel-collector-{slug}-ver-0-102-1:1"
    );
    validate_pinned_layer_arn(&layer_arn)?;
    let (region, arch, sha256) = (region.into(), arch.into(), sha.into());
    Ok(PinnedCollectorLayer {
        region,
        arch,
        version: 1,
        layer_arn,
        sha256,
    })
}
fn req(val: &str, f: &str) -> R<String> {
    let ok = !val.trim().is_empty() && !val.chars().any(char::is_control);
    ok.then(|| val.into())
        .ok_or_else(|| E::InvalidRequest(format!("invalid {f}")))
}
fn arch_ok(a: &str) -> R<&str> {
    match a {
        "x86_64" | "arm64" => Ok(a),
        o => Err(E::InvalidArch(o.into())),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct CreateFunctionRequest {
    pub function_name: String,
    pub runtime: String,
    pub handler: String,
    pub role: String,
    pub architectures: Vec<String>,
    pub memory_size: u32,
    pub timeout: u32,
    pub tracing_mode: String,
    pub layers: Vec<String>,
    pub environment: BTreeMap<String, String>,
    pub zip_sha256: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct UpdateFunctionCodeRequest {
    pub function_name: String,
    pub zip_sha256: String,
    pub architectures: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct PublishVersionRequest {
    pub function_name: String,
    pub code_sha256: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct UpsertAliasRequest {
    pub function_name: String,
    pub name: String,
    pub function_version: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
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

/// Pure builder for [`CreateFunctionRequest`], injecting the pinned collector when `sidecar`.
pub fn build_create_function(
    s: &FunctionSpec,
    r: &str,
    role: &str,
    sha: &str,
    ex: &[String],
) -> R<CreateFunctionRequest> {
    let function_name = req(s.fn_name.as_deref().unwrap_or(""), "fn_name")?;
    let (role, zip_sha256) = (req(role, "role_arn")?, req(sha, "zip_sha256")?);
    validate_region(r)?;
    let arch = arch_ok(s.fn_arch.as_deref().unwrap_or("x86_64"))?;
    let mut layers = Vec::with_capacity(ex.len() + 1);
    for arn in ex {
        validate_pinned_layer_arn(arn)?;
        layers.push(arn.clone());
    }
    let mut environment = s.fn_env.clone();
    match s.fn_collector.as_deref() {
        Some("sidecar") => {
            let pin = pinned_otel_collector_layer(r, arch)?;
            if !layers.contains(&pin.layer_arn) {
                layers.push(pin.layer_arn);
            }
            let k = OTEL_CONFIG_URI_ENV.into();
            environment
                .entry(k)
                .or_insert_with(|| DEFAULT_OTEL_CONFIG_URI.into());
        }
        None | Some("none") => {}
        Some(o) => return Err(E::InvalidRequest(format!("bad collector '{o}'"))),
    }
    let tr = ["PassThrough", "Active"][usize::from(s.fn_tracing.unwrap_or(true))];
    Ok(CreateFunctionRequest {
        function_name,
        runtime: "provided.al2023".into(),
        handler: "bootstrap".into(),
        role,
        architectures: vec![arch.into()],
        memory_size: s.fn_memory_mb.unwrap_or(256),
        timeout: s.fn_timeout_s.unwrap_or(5),
        tracing_mode: tr.into(),
        layers,
        environment,
        zip_sha256,
    })
}
pub fn build_update_function_code(n: &str, a: &str, sha: &str) -> R<UpdateFunctionCodeRequest> {
    let (function_name, zip_sha256) = (req(n, "function_name")?, req(sha, "zip_sha256")?);
    let architectures = vec![arch_ok(a)?.into()];
    Ok(UpdateFunctionCodeRequest {
        function_name,
        zip_sha256,
        architectures,
    })
}
pub fn build_publish_version(n: &str, sha: &str) -> R<PublishVersionRequest> {
    let (function_name, code_sha256) = (req(n, "function_name")?, req(sha, "code_sha256")?);
    Ok(PublishVersionRequest {
        function_name,
        code_sha256,
    })
}
pub fn build_upsert_alias(n: &str, alias: &str, ver: &str) -> R<UpsertAliasRequest> {
    if ver.parse::<u32>().is_err() {
        return Err(E::InvalidRequest(format!("bad version '{ver}'")));
    }
    let (function_name, name) = (req(n, "function_name")?, req(alias, "alias")?);
    Ok(UpsertAliasRequest {
        function_name,
        name,
        function_version: ver.into(),
    })
}
pub fn build_put_function_url(s: &FunctionSpec) -> R<PutFunctionUrlRequest> {
    let function_name = req(s.fn_name.as_deref().unwrap_or(""), "fn_name")?;
    let ch = s.fn_release_channel.as_deref().unwrap_or("");
    let qualifier = req(ch, "fn_release_channel")?;
    if qualifier == "$LATEST" {
        return Err(E::InvalidRequest("qualifier cannot be $LATEST".into()));
    }
    let pub_ = s.fn_endpoint.as_ref().and_then(|e| e.public) == Some(true);
    let auth_type = ["AWS_IAM", "NONE"][usize::from(pub_)].into();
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
        let (op, out) = match req {
            Q::CreateFunction(r) => ("create", format!("{P}:{}", r.function_name)),
            Q::UpdateFunctionCode(r) => ("update", r.zip_sha256.clone()),
            Q::PublishVersion(_) => {
                let mut v = self.next_version.borrow_mut();
                *v += 1;
                ("publish", v.to_string())
            }
            Q::UpsertAlias(r) => ("alias", format!("{P}:{}:{}", r.function_name, r.name)),
            Q::PutFunctionUrl(r) => ("url", format!("https://{}.on.aws/", r.function_name)),
        };
        if self.fail_op.borrow().as_deref() == Some(op) {
            return Err(E::ApiError(format!("fault on {op}")));
        }
        self.calls.borrow_mut().push(req.clone());
        Ok(out)
    }
}

/// Typed Lambda SDK adapter wrapping any [`LambdaApi`] implementation.
#[derive(Debug)]
pub struct SdkLambdaAdapter<A: LambdaApi> {
    pub api: A,
    pub region: String,
}
impl<A: LambdaApi> SdkLambdaAdapter<A> {
    pub fn new(api: A, region: &str) -> R<Self> {
        validate_region(region)?;
        let region = region.into();
        Ok(Self { api, region })
    }
    pub fn execute(&self, req: &LambdaRequest) -> R<String> {
        self.api.execute(req)
    }
}

/// Returns true only when `FORJAR_AWS_LIVE_SMOKE=1` is explicitly set.
pub fn live_smoke_enabled() -> bool {
    std::env::var(LIVE_SMOKE_ENV).is_ok_and(|v| v == "1")
}

#[cfg(test)]
mod tests {
    use super::{LambdaRequest as Q, *};
    use crate::core::types::neutral_types::FnEndpoint;
    use serde_json::json;

    fn sample(col: Option<&str>) -> FunctionSpec {
        FunctionSpec {
            fn_name: Some("gh-rx".into()),
            fn_arch: Some("arm64".into()),
            fn_collector: col.map(str::to_owned),
            fn_release_channel: Some("live".into()),
            fn_env: BTreeMap::from([("GH_SECRET".into(), "fleet/s".into())]),
            fn_endpoint: Some(FnEndpoint {
                public: Some(true),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn pinned_layers_and_rejections() {
        let (l, v) = (pinned_otel_collector_layer, validate_pinned_layer_arn);
        let x = l("us-east-1", "x86_64").expect("x");
        let a = l("eu-west-1", "arm64").expect("a");
        assert!(x.layer_arn.ends_with("amd64-ver-0-102-1:1") && x.sha256 != a.sha256);
        assert!(a.layer_arn.ends_with("arm64-ver-0-102-1:1"));
        assert_eq!(l("BAD", "x86_64"), Err(E::InvalidRegion("BAD".into())));
        assert_eq!(l("us-east-1", "riscv"), Err(E::InvalidArch("riscv".into())));
        assert_eq!(v(""), Err(E::UnpinnedLayer(String::new())));
        let p = "arn:aws:lambda:us-east-1:901920570463:layer:o";
        for sfx in [":latest", ":$LATEST", "", ":0"] {
            let bad = format!("{p}{sfx}");
            assert_eq!(v(&bad), Err(E::UnpinnedLayer(bad)));
        }
    }
    #[test]
    fn builders_snapshot_collector_fake_and_live_smoke() {
        let role = "arn:aws:iam::123456789012:role/gh-rx";
        let s = sample(Some("sidecar"));
        let cr = build_create_function(&s, "us-east-1", role, "s1", &[]).expect("cr");
        let snap = json!({
            "FunctionName": "gh-rx", "Runtime": "provided.al2023", "Handler": "bootstrap", "Role": role,
            "Architectures": ["arm64"], "MemorySize": 256, "Timeout": 5, "TracingMode": "Active", "ZipSha256": "s1",
            "Layers": ["arn:aws:lambda:us-east-1:901920570463:layer:aws-otel-collector-arm64-ver-0-102-1:1"],
            "Environment": { "GH_SECRET": "fleet/s", "OPENTELEMETRY_COLLECTOR_CONFIG_URI": "/var/task/collector.yaml" }
        });
        assert_eq!(serde_json::to_value(&cr).expect("j"), snap);
        let plain = build_create_function(&sample(None), "us-east-1", role, "s1", &[]).expect("p");
        assert!(plain.layers.is_empty() && !plain.environment.contains_key(OTEL_CONFIG_URI_ENV));
        let bad = ["arn:aws:lambda:us-east-1:123456789012:layer:x:latest".into()];
        assert!(build_create_function(&s, "us-east-1", role, "s1", &bad).is_err());
        let ad = SdkLambdaAdapter::new(FakeLambdaApi::default(), "us-east-1").expect("ad");
        let u = build_update_function_code("gh-rx", "arm64", "s2").expect("u");
        let p = build_publish_version("gh-rx", "s2").expect("p");
        let c = ad.execute(&Q::CreateFunction(cr)).expect("c");
        assert!(c.ends_with(":gh-rx") && ad.execute(&Q::UpdateFunctionCode(u)).expect("u") == "s2");
        let v = ad.execute(&Q::PublishVersion(p.clone())).expect("p");
        let ar = build_upsert_alias("gh-rx", "live", &v).expect("a");
        let ur = build_put_function_url(&s).expect("u");
        let al = ad.execute(&Q::UpsertAlias(ar)).expect("al");
        let url = ad.execute(&Q::PutFunctionUrl(ur)).expect("u");
        assert!(v == "1" && al.ends_with(":gh-rx:live") && url.contains("gh-rx"));
        assert_eq!(ad.api.calls.borrow().len(), 5);
        assert!(build_upsert_alias("gh-rx", "live", "$LATEST").is_err());
        *ad.api.fail_op.borrow_mut() = Some("publish".into());
        let err = ad.execute(&Q::PublishVersion(p));
        assert!(matches!(err, Err(E::ApiError(_))) && !live_smoke_enabled());
    }
}
