//! `forjar remediate` — compute the corrections a config's own policies
//! determine, and print the corrected document (paiml/forjar#356).
//!
//! It never writes. `forjar remediate > forjar.yaml.new` is the write, and the
//! operator performs it after reading the diff — which is short, because the
//! edit is anchored at the byte range of each corrected value and every other
//! byte of the document is copied through unchanged.

use crate::cli::commands::RemediateArgs;
use crate::core::remediate::{self, Report};

pub(crate) fn cmd_remediate(args: &RemediateArgs) -> Result<(), String> {
    let source = std::fs::read_to_string(&args.file)
        .map_err(|e| format!("cannot read {}: {}", args.file.display(), e))?;
    let config = crate::core::parser::parse_and_validate(&args.file)?;
    let report = remediate::remediate(&source, &config, Some(&args.policy_id))?;
    if args.json {
        println!("{}", to_json(&report)?);
    } else {
        print!("{}", report.updated_yaml);
        report_to_stderr(&report);
    }
    Ok(())
}

/// The human summary goes to stderr so the corrected document on stdout stays
/// redirectable.
fn report_to_stderr(report: &Report) {
    for fix in &report.applied {
        eprintln!(
            "fixed: {}.{} {} -> {} (line {}, per policy {})",
            fix.resource_id,
            fix.field,
            fix.from.as_deref().unwrap_or("<unset>"),
            fix.to,
            fix.line,
            fix.policy_id
        );
    }
    for v in &report.remaining {
        eprintln!(
            "not fixed: {} on {} [{}] — {}",
            v.policy_id, v.resource_id, v.rule_type, v.reason
        );
    }
    if let Some(note) = &report.scope_note {
        eprintln!("note: {note}");
    }
}

fn to_json(report: &Report) -> Result<String, String> {
    let applied: Vec<serde_json::Value> = report
        .applied
        .iter()
        .map(|f| {
            serde_json::json!({
                "policy_id": f.policy_id,
                "resource_id": f.resource_id,
                "field": f.field,
                "from": f.from,
                "to": f.to,
                "line": f.line,
            })
        })
        .collect();
    let remaining: Vec<serde_json::Value> = report
        .remaining
        .iter()
        .map(|v| {
            serde_json::json!({
                "policy_id": v.policy_id,
                "resource_id": v.resource_id,
                "message": v.message,
                "severity": v.severity,
                "rule_type": v.rule_type,
                "remediation_hint": v.remediation_hint,
                "reason": v.reason,
            })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({
        "remediations_applied": applied,
        "updated_yaml_content": report.updated_yaml,
        "remaining_violations": remaining,
        "changed": report.changed,
        "config_hash_before": report.hash_before,
        "config_hash_after": report.hash_after,
        "scope_note": report.scope_note,
    }))
    .map_err(|e| format!("JSON error: {e}"))
}

#[cfg(test)]
mod tests_to_json {
    use super::*;
    use crate::core::remediate::{ScalarFix, Unfixable};

    fn make_fix(from: Option<&str>, to: &str, line: usize) -> ScalarFix {
        ScalarFix {
            policy_id: "POL-1".to_string(),
            resource_id: "web".to_string(),
            field: "mode".to_string(),
            from: from.map(str::to_string),
            to: to.to_string(),
            line,
        }
    }

    fn make_unfixable(hint: Option<&str>, severity: &str) -> Unfixable {
        Unfixable {
            policy_id: "POL-2".to_string(),
            resource_id: "db".to_string(),
            message: "must be owned by root".to_string(),
            severity: severity.to_string(),
            rule_type: "assert".to_string(),
            remediation_hint: hint.map(str::to_string),
            reason: "no scalar value to rewrite".to_string(),
        }
    }

    fn make_report(
        applied: Vec<ScalarFix>,
        remaining: Vec<Unfixable>,
        changed: bool,
        scope_note: Option<&str>,
    ) -> Report {
        Report {
            applied,
            updated_yaml: "k: v\n".to_string(),
            remaining,
            changed,
            hash_before: "aaa111".to_string(),
            hash_after: "bbb222".to_string(),
            scope_note: scope_note.map(str::to_string),
        }
    }

    fn parse(report: &Report) -> serde_json::Value {
        serde_json::from_str(&to_json(report).unwrap()).unwrap()
    }

    #[test]
    fn applied_fix_carries_from_to_and_line_per_entry() {
        let report = make_report(
            vec![
                make_fix(Some("0644"), "0600", 7),
                make_fix(None, "0755", 42),
            ],
            vec![],
            true,
            None,
        );
        let v = parse(&report);
        let applied = v["remediations_applied"].as_array().unwrap();
        assert_eq!(applied.len(), 2);
        assert_eq!(applied[0]["policy_id"].as_str(), Some("POL-1"));
        assert_eq!(applied[0]["resource_id"].as_str(), Some("web"));
        assert_eq!(applied[0]["field"].as_str(), Some("mode"));
        assert_eq!(applied[0]["from"].as_str(), Some("0644"));
        assert_eq!(applied[0]["to"].as_str(), Some("0600"));
        assert_eq!(applied[0]["line"].as_u64(), Some(7));
        assert!(applied[1]["from"].is_null());
        assert_eq!(applied[1]["to"].as_str(), Some("0755"));
        assert_eq!(applied[1]["line"].as_u64(), Some(42));
    }

    #[test]
    fn unfixable_hint_is_null_when_absent_and_text_when_present() {
        let report = make_report(
            vec![],
            vec![
                make_unfixable(Some("set mode to 0600"), "error"),
                make_unfixable(None, "warning"),
            ],
            false,
            None,
        );
        let v = parse(&report);
        let remaining = v["remaining_violations"].as_array().unwrap();
        assert_eq!(remaining.len(), 2);
        assert_eq!(
            remaining[0]["message"].as_str(),
            Some("must be owned by root")
        );
        assert_eq!(remaining[0]["rule_type"].as_str(), Some("assert"));
        assert_eq!(remaining[0]["severity"].as_str(), Some("error"));
        assert_eq!(
            remaining[0]["remediation_hint"].as_str(),
            Some("set mode to 0600")
        );
        assert_eq!(remaining[1]["severity"].as_str(), Some("warning"));
        assert!(remaining[1]["remediation_hint"].is_null());
        assert_eq!(
            remaining[1]["reason"].as_str(),
            Some("no scalar value to rewrite")
        );
        for entry in remaining {
            assert_eq!(entry["policy_id"].as_str(), Some("POL-2"));
            assert_eq!(entry["resource_id"].as_str(), Some("db"));
            assert_eq!(entry["message"].as_str(), Some("must be owned by root"));
            assert_eq!(entry["rule_type"].as_str(), Some("assert"));
            assert_eq!(entry["reason"].as_str(), Some("no scalar value to rewrite"));
        }
    }

    #[test]
    fn changed_and_scope_note_follow_the_report() {
        let untouched = parse(&make_report(vec![], vec![], false, None));
        assert_eq!(untouched["changed"].as_bool(), Some(false));
        assert!(untouched["scope_note"].is_null());
        assert!(untouched["remediations_applied"]
            .as_array()
            .unwrap()
            .is_empty());
        assert!(untouched["remaining_violations"]
            .as_array()
            .unwrap()
            .is_empty());

        let edited = parse(&make_report(
            vec![make_fix(Some("0644"), "0600", 3)],
            vec![],
            true,
            Some("compliance packs were not evaluated"),
        ));
        assert_eq!(edited["changed"].as_bool(), Some(true));
        assert_eq!(
            edited["scope_note"].as_str(),
            Some("compliance packs were not evaluated")
        );
    }

    #[test]
    fn hashes_and_corrected_document_map_to_their_keys() {
        let cases = [
            ("aaa111", "bbb222", "k: v\n"),
            ("ccc333", "ddd444", "x: 1\n"),
        ];
        for (before, after, yaml) in cases {
            let mut report = make_report(vec![], vec![], false, None);
            report.hash_before = before.to_string();
            report.hash_after = after.to_string();
            report.updated_yaml = yaml.to_string();
            let v = parse(&report);
            assert_eq!(v["config_hash_before"].as_str(), Some(before));
            assert_eq!(v["config_hash_after"].as_str(), Some(after));
            assert_eq!(v["updated_yaml_content"].as_str(), Some(yaml));
        }
    }
}
