//! What one `validate --check-*` flag found, read from its JSON (#1555).
//!
//! Its exit code can not be used: most of these flags exit 0 whatever they
//! find. The findings are the one list in the document. The flags that print
//! something else are named below, and a document that fits neither way is no
//! verdict, never a pass.

use super::verdict::Verdict;
use serde_json::Value;

/// Flags that print scores or a listing, with no line between good and bad.
pub const REPORTS: &[&str] = &[
    "drift-risk",
    "group-consistency",
    "recipe-purity",
    "reproducibility-score",
    "resource-config-maturity",
    "resource-content-drift-risk",
    "resource-drift-risk",
    "resource-health-correlation",
    "resource-machine-balance",
    "resource-tag-completeness",
    "resource-type-coverage-per-machine",
];

/// Where a flag that prints more than one list, or none, keeps its result.
const ELSEWHERE: &[(&str, &str)] = &[
    ("drift-coverage", "/ok"),
    ("idempotency", "/issues"),
    (
        "resource-content-length-limit",
        "/content_length/violations",
    ),
    (
        "resource-dependency-completeness-audit",
        "/dependency_completeness/missing",
    ),
    (
        "resource-dependency-depth-variance",
        "/dependency_depth_variance/warnings",
    ),
    (
        "resource-dependency-ordering-consistency",
        "/check_resource_dependency_ordering_consistency/details",
    ),
    (
        "resource-gpu-backend-consistency",
        "/gpu_backend_consistency/consistent",
    ),
    ("resource-groups", "/empty_count"),
    ("resource-limits", "/violations"),
    (
        "resource-machine-coverage-gap",
        "/machine_coverage_gaps/gaps",
    ),
    (
        "resource-machine-distribution-balance",
        "/distribution_balance/balanced",
    ),
    ("resource-path-depth-limit", "/path_depth/violations"),
    ("resource-provider-diversity", "/provider_diversity/warning"),
    (
        "resource-provider-version-pinning",
        "/check_resource_provider_version_pinning/unpinned",
    ),
    ("resource-tag-key-naming", "/tag_key_naming/violations"),
    (
        "resource-tag-value-format",
        "/check_resource_tag_value_format/details",
    ),
    ("strict-deps", "/violations"),
];

/// The only list of a document: the document itself, or its one list field.
fn only_list(doc: &Value) -> Option<&Value> {
    if doc.is_array() {
        return Some(doc);
    }
    let mut lists = doc.as_object()?.values().filter(|v| v.is_array());
    lists.next().filter(|_| lists.next().is_none())
}

fn as_text(finding: &Value) -> String {
    finding
        .as_str()
        .map_or_else(|| finding.to_string(), str::to_string)
}

/// The findings of a rule, or `None` when the document does not say.
fn findings(rule: &str, doc: &Value) -> Option<Vec<String>> {
    let place = ELSEWHERE.iter().find(|(name, _)| *name == rule);
    let result = place.map_or_else(|| only_list(doc), |(_, at)| doc.pointer(at))?;
    let one = |bad: bool| {
        if bad {
            vec![doc.to_string()]
        } else {
            Vec::new()
        }
    };
    match result {
        Value::Array(list) => Some(list.iter().map(as_text).collect()),
        Value::Number(n) => Some(one(n.as_f64() != Some(0.0))),
        // `warning: true` is bad news; `ok`, `balanced`, `consistent: true` is good.
        Value::Bool(b) => Some(one(*b == (rule == "resource-provider-diversity"))),
        _ => None,
    }
}

/// The verdict on one flag, from its exit code and what it printed.
pub fn judge(rule: &str, exit: Option<i32>, stdout: &str) -> (Verdict, Vec<String>) {
    match exit {
        Some(code @ (0 | 1)) => judge_text(rule, code, stdout),
        Some(code) => (Verdict::NoVerdict, vec![format!("exited {code}")]),
        None => (Verdict::Broken, vec!["was killed".to_string()]),
    }
}

/// [`judge`] for a flag that ended with 0 or 1.
fn judge_text(rule: &str, code: i32, stdout: &str) -> (Verdict, Vec<String>) {
    let Ok(doc) = serde_json::from_str::<Value>(stdout) else {
        return (Verdict::Broken, vec!["--json printed no JSON".to_string()]);
    };
    match findings(rule, &doc) {
        Some(found) if !found.is_empty() => (Verdict::Fail, found),
        Some(_) if code == 0 => (Verdict::Pass, Vec::new()),
        _ => (
            Verdict::NoVerdict,
            vec![format!("exited {code}, and its JSON names no result")],
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findings_decide_and_the_exit_code_does_not() {
        let v = |rule, exit, out| judge(rule, exit, out).0;
        assert_eq!(
            v("unused", Some(0), r#"{"unused":["a"],"count":1}"#),
            Verdict::Fail
        );
        assert_eq!(
            v("unused", Some(0), r#"{"unused":[],"count":0}"#),
            Verdict::Pass
        );
        assert_eq!(
            v("security", Some(0), r#"[{"resource":"a"}]"#),
            Verdict::Fail
        );
        assert_eq!(
            v(
                "resource-limits",
                Some(0),
                r#"{"resource_limits":[1],"violations":0}"#
            ),
            Verdict::Pass
        );
        assert_eq!(
            v(
                "resource-limits",
                Some(0),
                r#"{"resource_limits":[1],"violations":2}"#
            ),
            Verdict::Fail
        );
        assert_eq!(
            v("drift-coverage", Some(0), r#"{"ok":false}"#),
            Verdict::Fail
        );
        assert_eq!(
            v(
                "resource-provider-diversity",
                Some(0),
                r#"{"provider_diversity":{"warning":true}}"#
            ),
            Verdict::Fail
        );
    }

    #[test]
    fn what_can_not_be_read_is_never_a_pass() {
        let v = |exit, out| judge("unused", exit, out).0;
        assert_eq!(v(Some(0), r#"{"a":[],"b":[]}"#), Verdict::NoVerdict);
        assert_eq!(v(Some(0), r#"{"count":0}"#), Verdict::NoVerdict);
        assert_eq!(v(Some(1), r#"{"unused":[]}"#), Verdict::NoVerdict);
        assert_eq!(v(Some(3), r#"{"errors":["x"]}"#), Verdict::NoVerdict);
        assert_eq!(v(Some(0), "all good"), Verdict::Broken);
        assert_eq!(v(None, ""), Verdict::Broken);
    }
}
