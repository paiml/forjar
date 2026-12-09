//! FJ-SERVERLESS-001 W23: canary contract runner gate, runtime span watcher,
//! and andon tripwire file (spec §10.1 W23 & §11).

use crate::core::error::ForjarError;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::{fmt, fs, io};

/// Result of running a single contract check against a canary candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanaryCheck {
    pub contract_id: String,
    pub passed: bool,
    pub detail: String,
}

/// Promotion decision produced by [`evaluate_canary`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CanaryVerdict {
    Promote { passed: usize },
    Reject { failed: Vec<CanaryCheck> },
}

/// Runtime telemetry span inspected by [`watch_spans`] for contract violations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeSpan {
    pub trace_id: String,
    pub resource_id: String,
    pub duration_ms: u64,
    pub error: Option<String>,
    pub dlq_depth: u64,
}

/// Threshold policy enforced on observed [`RuntimeSpan`] records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpanPolicy {
    pub max_duration_ms: u64,
    pub max_dlq_depth: u64,
    pub allow_errors: bool,
}

/// One andon tripwire event triggered by a violating runtime span.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AndonTrip {
    pub resource_id: String,
    pub trace_id: String,
    pub reason: String,
}

/// Typed failure taxonomy for canary evaluation and andon file persistence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AndonError {
    NoChecks,
    Io(String),
    Parse(String),
}

impl fmt::Display for AndonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoChecks => f.write_str("canary evaluation requires at least one contract check"),
            Self::Io(msg) => write!(f, "andon I/O error: {msg}"),
            Self::Parse(msg) => write!(f, "andon parse error: {msg}"),
        }
    }
}

impl std::error::Error for AndonError {}

impl From<AndonError> for ForjarError {
    fn from(err: AndonError) -> Self {
        match &err {
            AndonError::Io(_) => Self::other(err.to_string()),
            AndonError::NoChecks | AndonError::Parse(_) => Self::validation(err.to_string()),
        }
    }
}

fn io_err(err: io::Error) -> AndonError {
    AndonError::Io(err.to_string())
}

/// Evaluate canary contract checks; refuses empty input and promotes only when
/// every check passed so a broken candidate is never promoted.
pub fn evaluate_canary(checks: &[CanaryCheck]) -> Result<CanaryVerdict, AndonError> {
    if checks.is_empty() {
        return Err(AndonError::NoChecks);
    }
    let failed: Vec<CanaryCheck> = checks.iter().filter(|c| !c.passed).cloned().collect();
    if failed.is_empty() {
        Ok(CanaryVerdict::Promote {
            passed: checks.len(),
        })
    } else {
        Ok(CanaryVerdict::Reject { failed })
    }
}

fn push_trip(trips: &mut Vec<AndonTrip>, span: &RuntimeSpan, reason: String) {
    trips.push(AndonTrip {
        resource_id: span.resource_id.clone(),
        trace_id: span.trace_id.clone(),
        reason,
    });
}

fn inspect_span(span: &RuntimeSpan, policy: &SpanPolicy, trips: &mut Vec<AndonTrip>) {
    if span.duration_ms > policy.max_duration_ms {
        push_trip(
            trips,
            span,
            format!(
                "duration {}ms exceeds max {}ms",
                span.duration_ms, policy.max_duration_ms
            ),
        );
    }
    if span.dlq_depth > policy.max_dlq_depth {
        push_trip(
            trips,
            span,
            format!(
                "dlq_depth {} exceeds max {}",
                span.dlq_depth, policy.max_dlq_depth
            ),
        );
    }
    if !policy.allow_errors {
        if let Some(err) = &span.error {
            push_trip(trips, span, format!("span error: {err}"));
        }
    }
}

/// Inspect every runtime span against `policy` and emit an [`AndonTrip`] for
/// each duration, DLQ depth, or disallowed error violation.
pub fn watch_spans(spans: &[RuntimeSpan], policy: &SpanPolicy) -> Vec<AndonTrip> {
    let mut trips = Vec::new();
    for span in spans {
        inspect_span(span, policy, &mut trips);
    }
    trips
}

/// Write a deterministic JSON andon file when `trips` is non-empty (`Ok(true)`),
/// or remove/skip creating the file when `trips` is empty (`Ok(false)`).
pub fn write_andon_file(path: &Path, trips: &[AndonTrip]) -> Result<bool, AndonError> {
    if trips.is_empty() {
        return match fs::remove_file(path) {
            Ok(()) => Ok(false),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(io_err(e)),
        };
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(io_err)?;
        }
    }
    let json = serde_json::to_string_pretty(trips).map_err(|e| AndonError::Parse(e.to_string()))?;
    fs::write(path, json).map_err(io_err)?;
    Ok(true)
}

/// Return `true` when `andon_path` exists and records an active trip for
/// `resource_id`, blocking applies/merges of the violating resource (§11).
pub fn is_resource_blocked(andon_path: &Path, resource_id: &str) -> Result<bool, AndonError> {
    let raw = match fs::read_to_string(andon_path) {
        Ok(content) => content,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(io_err(e)),
    };
    let trips: Vec<AndonTrip> =
        serde_json::from_str(&raw).map_err(|e| AndonError::Parse(e.to_string()))?;
    Ok(trips.iter().any(|t| t.resource_id == resource_id))
}

#[cfg(test)]
mod tests {
    use super::{AndonError as E, *};
    use crate::core::error::ErrorClass as C;

    fn check(id: &str, passed: bool, detail: &str) -> CanaryCheck {
        CanaryCheck {
            contract_id: id.into(),
            passed,
            detail: detail.into(),
        }
    }

    fn span(res: &str, trace: &str, dur: u64, err: Option<&str>, dlq: u64) -> RuntimeSpan {
        RuntimeSpan {
            trace_id: trace.into(),
            resource_id: res.into(),
            duration_ms: dur,
            error: err.map(Into::into),
            dlq_depth: dlq,
        }
    }

    #[test]
    fn canary_promotes_only_when_all_checks_pass() {
        assert_eq!(evaluate_canary(&[]), Err(E::NoChecks));

        let passing = [
            check("c-latency", true, "p99=12ms"),
            check("c-schema", true, "valid"),
        ];
        assert_eq!(
            evaluate_canary(&passing),
            Ok(CanaryVerdict::Promote { passed: 2 })
        );

        let broken = [
            check("c-latency", true, "ok"),
            check("c-schema", false, "missing field"),
        ];
        assert_eq!(
            evaluate_canary(&broken),
            Ok(CanaryVerdict::Reject {
                failed: vec![broken[1].clone()],
            })
        );
    }

    #[test]
    fn watch_spans_trips_on_duration_dlq_and_errors() {
        let policy = SpanPolicy {
            max_duration_ms: 500,
            max_dlq_depth: 0,
            allow_errors: false,
        };
        let clean = [span("fn-a", "t-1", 500, None, 0)];
        assert!(watch_spans(&clean, &policy).is_empty());

        let violating = [
            span("fn-slow", "t-2", 750, None, 0),
            span("fn-dlq", "t-3", 100, None, 3),
            span("fn-err", "t-4", 100, Some("oom"), 0),
        ];
        let trips = watch_spans(&violating, &policy);
        assert_eq!(trips.len(), 3);
        assert_eq!(trips[0].resource_id, "fn-slow");
        assert!(trips[0].reason.contains("750ms"));
        assert_eq!(trips[1].resource_id, "fn-dlq");
        assert!(trips[1].reason.contains("dlq_depth 3"));
        assert_eq!(trips[2].resource_id, "fn-err");
        assert!(trips[2].reason.contains("oom"));

        let permissive = SpanPolicy {
            allow_errors: true,
            ..policy
        };
        assert!(watch_spans(&[span("fn-err", "t-5", 10, Some("warn"), 0)], &permissive).is_empty());
    }

    #[test]
    fn andon_file_round_trip_blocks_violating_resource_only() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let andon = tmp.path().join("state").join("andon.json");

        assert_eq!(is_resource_blocked(&andon, "fn-a"), Ok(false));
        assert_eq!(write_andon_file(&andon, &[]), Ok(false));
        assert!(!andon.exists());

        let policy = SpanPolicy {
            max_duration_ms: 200,
            max_dlq_depth: 0,
            allow_errors: false,
        };
        let trips = watch_spans(&[span("fn-a", "t-9", 900, None, 0)], &policy);
        assert_eq!(write_andon_file(&andon, &trips), Ok(true));
        assert!(andon.is_file());
        assert_eq!(is_resource_blocked(&andon, "fn-a"), Ok(true));
        assert_eq!(is_resource_blocked(&andon, "fn-other"), Ok(false));

        assert_eq!(write_andon_file(&andon, &[]), Ok(false));
        assert!(!andon.exists());
        assert_eq!(is_resource_blocked(&andon, "fn-a"), Ok(false));

        fs::write(&andon, "{bad json").expect("write malformed");
        assert!(matches!(
            is_resource_blocked(&andon, "fn-a"),
            Err(E::Parse(_))
        ));
        assert!(matches!(
            is_resource_blocked(tmp.path(), "fn-a"),
            Err(E::Io(_))
        ));
        assert!(matches!(write_andon_file(tmp.path(), &[]), Err(E::Io(_))));
    }

    #[test]
    fn display_and_forjar_error_conversions_cover_all_variants() {
        let verify = |err: E, class: C, needle: &str| {
            let text = err.to_string();
            assert!(text.contains(needle), "'{text}' missing '{needle}'");
            let fe: ForjarError = err.into();
            assert_eq!((fe.class(), fe.message()), (class, text.as_str()));
        };
        verify(E::NoChecks, C::Validation, "at least one contract check");
        verify(E::Parse("eof".into()), C::Validation, "andon parse error");
        verify(E::Io("denied".into()), C::Other, "andon I/O error");
    }

    #[test]
    fn canary_andon_structs_deny_unknown_fields() {
        fn assert_strict<
            T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
        >(
            item: &T,
            extra_key: &str,
        ) {
            let val = serde_json::to_value(item).expect("serialize");
            assert_eq!(
                serde_json::from_value::<T>(val.clone()).expect("roundtrip"),
                *item
            );
            let mut bad = val;
            bad[extra_key] = serde_json::json!(true);
            assert!(serde_json::from_value::<T>(bad)
                .unwrap_err()
                .to_string()
                .contains(extra_key));
        }

        let chk = CanaryCheck {
            contract_id: "C-14".into(),
            passed: true,
            detail: "ok".into(),
        };
        let sp = span("fn-a", "t-1", 50, None, 0);
        let pol = SpanPolicy {
            max_duration_ms: 200,
            max_dlq_depth: 0,
            allow_errors: false,
        };
        let trip = AndonTrip {
            resource_id: "fn-a".into(),
            trace_id: "t-1".into(),
            reason: "err".into(),
        };
        assert_strict(&chk, "extra_check");
        assert_strict(&sp, "extra_span");
        assert_strict(&pol, "extra_policy");
        assert_strict(&trip, "extra_trip");
    }
}
