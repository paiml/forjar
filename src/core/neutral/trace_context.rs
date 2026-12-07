//! FJ-SERVERLESS-001 W20: W3C `traceparent`, X-Ray time-prefixed 128-bit trace IDs,
//! and loopback-only OpenTelemetry Collector config generation (§5.4).

use crate::core::error::ForjarError;
use std::fmt;

/// Typed errors for W3C / X-Ray trace context parsing and construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceError {
    InvalidFormat(String),
    UnsupportedVersion(String),
    ZeroTraceId,
    ZeroSpanId,
    InvalidHex(String),
    InvalidRegion(String),
    InvalidFilePath(String),
}

impl fmt::Display for TraceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFormat(s) => write!(f, "invalid traceparent format: {s}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported traceparent version: {v}"),
            Self::ZeroTraceId => write!(f, "trace-id must not be all zeros"),
            Self::ZeroSpanId => write!(f, "parent-id (span-id) must not be all zeros"),
            Self::InvalidHex(s) => write!(f, "invalid lowercase hex in trace header: {s}"),
            Self::InvalidRegion(r) => write!(f, "invalid AWS region for X-Ray exporter: {r}"),
            Self::InvalidFilePath(p) => write!(f, "invalid local trace file path: {p}"),
        }
    }
}

impl std::error::Error for TraceError {}

impl From<TraceError> for ForjarError {
    fn from(err: TraceError) -> Self {
        ForjarError::validation(err.to_string())
    }
}

/// 128-bit W3C trace identifier with X-Ray-compatible 32-bit epoch-seconds prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TraceId([u8; 16]);

/// 64-bit W3C span identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SpanId([u8; 8]);

/// W3C Trace Context (`traceparent`) with X-Ray `AWSTraceHeader` projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TraceContext {
    pub trace_id: TraceId,
    pub parent_id: SpanId,
    pub flags: u8,
}

impl TraceId {
    /// Construct a time-prefixed 128-bit trace ID accepted by both W3C and AWS X-Ray.
    pub fn from_epoch_and_entropy(epoch_secs: u32, entropy: [u8; 12]) -> Result<Self, TraceError> {
        let mut bytes = [0u8; 16];
        bytes[..4].copy_from_slice(&epoch_secs.to_be_bytes());
        bytes[4..].copy_from_slice(&entropy);
        if bytes.iter().all(|&b| b == 0) {
            return Err(TraceError::ZeroTraceId);
        }
        Ok(Self(bytes))
    }

    /// Parse 32 lowercase hex characters into a non-zero 128-bit trace ID.
    pub fn from_hex(hex: &str) -> Result<Self, TraceError> {
        let bytes: [u8; 16] = decode_lower_hex(hex)?;
        if bytes.iter().all(|&b| b == 0) {
            return Err(TraceError::ZeroTraceId);
        }
        Ok(Self(bytes))
    }

    /// Encode as 32 lowercase hex characters.
    pub fn to_hex(&self) -> String {
        encode_lower_hex(&self.0)
    }

    /// Extract the leading 32-bit Unix epoch timestamp prefix.
    pub fn epoch_secs(&self) -> u32 {
        u32::from_be_bytes([self.0[0], self.0[1], self.0[2], self.0[3]])
    }
}

impl SpanId {
    /// Construct a non-zero 64-bit span ID.
    pub fn from_bytes(bytes: [u8; 8]) -> Result<Self, TraceError> {
        if bytes.iter().all(|&b| b == 0) {
            return Err(TraceError::ZeroSpanId);
        }
        Ok(Self(bytes))
    }

    /// Parse 16 lowercase hex characters into a non-zero 64-bit span ID.
    pub fn from_hex(hex: &str) -> Result<Self, TraceError> {
        let bytes: [u8; 8] = decode_lower_hex(hex)?;
        Self::from_bytes(bytes)
    }

    /// Encode as 16 lowercase hex characters.
    pub fn to_hex(&self) -> String {
        encode_lower_hex(&self.0)
    }
}

impl TraceContext {
    /// Create a sampled (`flags = 0x01`) root trace context.
    pub fn root(trace_id: TraceId, span_id: SpanId) -> Self {
        Self {
            trace_id,
            parent_id: span_id,
            flags: 0x01,
        }
    }

    /// Derive a child span context preserving the exact same `trace_id` and `flags`.
    pub fn child(&self, child_span_id: SpanId) -> Self {
        Self {
            trace_id: self.trace_id,
            parent_id: child_span_id,
            flags: self.flags,
        }
    }

    /// Whether the W3C sampled flag (bit 0) is set.
    pub fn is_sampled(&self) -> bool {
        (self.flags & 0x01) != 0
    }

    /// Format as W3C `traceparent` header: `00-<32hex>-<16hex>-<2hex>`.
    pub fn to_traceparent(&self) -> String {
        format!(
            "00-{}-{}-{:02x}",
            self.trace_id.to_hex(),
            self.parent_id.to_hex(),
            self.flags
        )
    }

    /// Format as AWS X-Ray `AWSTraceHeader`: `Root=1-<8hex>-<24hex>;Parent=<16hex>;Sampled=<0|1>`.
    pub fn to_xray_header(&self) -> String {
        let hex = self.trace_id.to_hex();
        let sampled = u8::from(self.is_sampled());
        format!(
            "Root=1-{}-{};Parent={};Sampled={sampled}",
            &hex[..8],
            &hex[8..],
            self.parent_id.to_hex()
        )
    }

    /// Parse a strict W3C `traceparent` header (version `00`).
    pub fn parse_traceparent(raw: &str) -> Result<Self, TraceError> {
        let parts: Vec<&str> = raw.trim().split('-').collect();
        if parts.len() != 4 {
            return Err(TraceError::InvalidFormat(raw.into()));
        }
        if parts[0] != "00" {
            return Err(TraceError::UnsupportedVersion(parts[0].into()));
        }
        let trace_id = TraceId::from_hex(parts[1])?;
        let parent_id = SpanId::from_hex(parts[2])?;
        let flags_bytes: [u8; 1] = decode_lower_hex(parts[3])?;
        Ok(Self {
            trace_id,
            parent_id,
            flags: flags_bytes[0],
        })
    }
}

/// Generate the §5.4 loopback-only OpenTelemetry Collector config forwarding to AWS X-Ray
/// (and optional local file exporter). Always binds `127.0.0.1:4318`, never a public address.
pub fn otel_collector_config_yaml(
    xray_region: &str,
    local_file_path: Option<&str>,
) -> Result<String, TraceError> {
    if xray_region.is_empty()
        || !xray_region
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(TraceError::InvalidRegion(xray_region.into()));
    }
    let (file_exporter, exporters_list) = match local_file_path {
        Some(path) => {
            if path.is_empty()
                || !path.starts_with('/')
                || path.bytes().any(|b| {
                    b.is_ascii_control()
                        || b.is_ascii_whitespace()
                        || matches!(b, b'"' | b'\'' | b'\\' | b'#' | b':')
                })
            {
                return Err(TraceError::InvalidFilePath(path.into()));
            }
            (format!("  file:\n    path: {path}\n"), "[awsxray, file]")
        }
        None => (String::new(), "[awsxray]"),
    };
    Ok(format!(
        "receivers:\n  otlp:\n    protocols:\n      http:\n        endpoint: 127.0.0.1:4318\n\
         exporters:\n  awsxray:\n    region: {xray_region}\n{file_exporter}\
         service:\n  pipelines:\n    traces:\n      receivers: [otlp]\n      exporters: {exporters_list}\n"
    ))
}

fn encode_lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_lower_hex<const N: usize>(s: &str) -> Result<[u8; N], TraceError> {
    if s.len() != N * 2 {
        return Err(TraceError::InvalidHex(s.into()));
    }
    let mut out = [0u8; N];
    let bytes = s.as_bytes();
    for i in 0..N {
        let hi = hex_nibble(bytes[i * 2]).ok_or_else(|| TraceError::InvalidHex(s.into()))?;
        let lo = hex_nibble(bytes[i * 2 + 1]).ok_or_else(|| TraceError::InvalidHex(s.into()))?;
        out[i] = (hi << 4) | lo;
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_spans_share_one_trace_id_and_xray_root() {
        let tid =
            TraceId::from_epoch_and_entropy(0x6754_1234, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12])
                .expect("valid trace id");
        assert_eq!(tid.epoch_secs(), 0x6754_1234);

        let s1 = TraceContext::root(
            tid,
            SpanId::from_bytes([0, 0, 0, 0, 0, 0, 0, 1]).expect("s1"),
        );
        let s2 = s1.child(SpanId::from_bytes([0, 0, 0, 0, 0, 0, 0, 2]).expect("s2"));
        let s3 = s2.child(SpanId::from_bytes([0, 0, 0, 0, 0, 0, 0, 3]).expect("s3"));

        assert_eq!(s1.trace_id, s2.trace_id);
        assert_eq!(s2.trace_id, s3.trace_id);
        assert_ne!(s1.parent_id, s2.parent_id);
        assert_ne!(s2.parent_id, s3.parent_id);

        let tp = s3.to_traceparent();
        assert_eq!(
            tp,
            "00-675412340102030405060708090a0b0c-0000000000000003-01"
        );
        assert_eq!(TraceContext::parse_traceparent(&tp).expect("roundtrip"), s3);
        assert_eq!(
            s3.to_xray_header(),
            "Root=1-67541234-0102030405060708090a0b0c;Parent=0000000000000003;Sampled=1"
        );
    }

    #[test]
    fn rejects_invalid_versions_zeros_and_uppercase_hex() {
        assert!(matches!(
            TraceId::from_epoch_and_entropy(0, [0; 12]),
            Err(TraceError::ZeroTraceId)
        ));
        assert!(matches!(
            SpanId::from_bytes([0; 8]),
            Err(TraceError::ZeroSpanId)
        ));
        assert!(matches!(
            TraceContext::parse_traceparent("bad"),
            Err(TraceError::InvalidFormat(_))
        ));
        assert!(matches!(
            TraceContext::parse_traceparent(
                "01-675412340102030405060708090a0b0c-0000000000000003-01"
            ),
            Err(TraceError::UnsupportedVersion(_))
        ));
        assert!(matches!(
            TraceContext::parse_traceparent(
                "00-00000000000000000000000000000000-0000000000000003-01"
            ),
            Err(TraceError::ZeroTraceId)
        ));
        assert!(matches!(
            TraceContext::parse_traceparent(
                "00-675412340102030405060708090a0b0c-0000000000000000-01"
            ),
            Err(TraceError::ZeroSpanId)
        ));
        assert!(matches!(
            TraceContext::parse_traceparent(
                "00-675412340102030405060708090A0B0C-0000000000000003-01"
            ),
            Err(TraceError::InvalidHex(_))
        ));
        let err: ForjarError = TraceError::ZeroTraceId.into();
        assert!(err.to_string().contains("all zeros"));
    }

    #[test]
    fn collector_config_binds_loopback_only_and_forwards_to_xray() {
        let cfg = otel_collector_config_yaml("us-east-1", Some("/tmp/traces.json"))
            .expect("collector yaml");
        assert!(cfg.contains("endpoint: 127.0.0.1:4318"));
        assert!(!cfg.contains("0.0.0.0"));
        assert!(cfg.contains("region: us-east-1"));
        assert!(cfg.contains("exporters: [awsxray, file]"));

        let prod_cfg = otel_collector_config_yaml("us-west-2", None).expect("prod yaml");
        assert!(prod_cfg.contains("exporters: [awsxray]"));
        assert!(matches!(
            otel_collector_config_yaml("US_EAST_1", None),
            Err(TraceError::InvalidRegion(_))
        ));
        assert!(matches!(
            otel_collector_config_yaml("us-east-1", Some("/tmp/x\n  endpoint: 0.0.0.0:4318")),
            Err(TraceError::InvalidFilePath(_))
        ));
        assert!(matches!(
            otel_collector_config_yaml("us-east-1", Some("relative/path.json")),
            Err(TraceError::InvalidFilePath(_))
        ));
    }
}
