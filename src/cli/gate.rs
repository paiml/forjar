//! `forjar gate verify-proof` (#2033). Fails closed: every path returns an error
//! starting `NOT VERIFIED`. The claim checks decide; the freshness check is not
//! wired, so a fully matching token still does not verify.

use super::commands::GateCmd;
use crate::core::error::ForjarError;
use crate::core::gate_comply::{report, report_exit_code, Outcome, Row};
use crate::core::gate_proof::Bundle;
use crate::core::gate_token::{check_signed, Claims, Expect};
use std::path::Path;

pub(crate) fn dispatch_gate(cmd: GateCmd) -> Result<(), ForjarError> {
    match cmd {
        GateCmd::VerifyProof(a) => verify_proof(
            &a.bundle,
            a.token.as_deref(),
            &a.repository,
            &a.workflow,
            &a.git_ref,
        ),
        GateCmd::Comply(a) => comply(a.gate.as_deref(), a.all, &a.file, a.json),
    }
}

/// `forjar gate comply`: print the C1 and C2 rows and exit with the report's code.
/// C2 is unmeasured until a generator is named, so no gate passes overall and
/// every run exits 2 at best. A run that evaluates nothing (no target, unknown
/// gate, no gates, unreadable config) exits 2 with the reason on stderr.
fn comply(gate: Option<&str>, all: bool, file: &Path, json: bool) -> Result<(), ForjarError> {
    let rows = comply_rows(gate, all, file).unwrap_or_else(|e| {
        eprintln!("error: {e}");
        std::process::exit(2)
    });
    if json {
        let items: Vec<serde_json::Value> = rows.iter().map(row_json).collect();
        println!("{}", serde_json::Value::Array(items));
    } else {
        for r in &rows {
            println!("{}", row_line(r));
        }
    }
    std::process::exit(report_exit_code(&rows))
}

fn comply_rows(gate: Option<&str>, all: bool, file: &Path) -> Result<Vec<Row>, ForjarError> {
    if gate.is_none() && !all {
        return Err(ForjarError::validation("name a gate or pass --all"));
    }
    let config = crate::core::parser::parse_config_file(file).map_err(ForjarError::validation)?;
    let rows = report(&config, gate)?;
    if rows.is_empty() {
        return Err(ForjarError::validation("no gates to evaluate"));
    }
    Ok(rows)
}

fn row_line(r: &Row) -> String {
    match &r.outcome {
        Outcome::Pass => format!("GATE {} {} PASS", r.gate, r.rule),
        Outcome::Fail(reason) => format!("GATE {} {} FAIL {reason}", r.gate, r.rule),
        Outcome::NotMeasured(reason) => {
            format!("GATE {} {} NOT MEASURED {reason}", r.gate, r.rule)
        }
    }
}

fn row_json(r: &Row) -> serde_json::Value {
    let (result, reason) = match &r.outcome {
        Outcome::Pass => ("pass", None),
        Outcome::Fail(reason) => ("fail", Some(reason.as_str())),
        Outcome::NotMeasured(reason) => ("not_measured", Some(*reason)),
    };
    serde_json::json!({
        "gate": r.gate,
        "rule": r.rule,
        "result": result,
        "reason": reason,
    })
}

fn verify_proof(
    bundle_path: &Path,
    token_path: Option<&Path>,
    repository: &str,
    workflow: &str,
    git_ref: &str,
) -> Result<(), ForjarError> {
    let shown = bundle_path.display();
    let text = std::fs::read_to_string(bundle_path)
        .map_err(|e| ForjarError::other(format!("cannot read bundle {shown}: {e}")))?;
    let bundle: Bundle = serde_json::from_str(&text)
        .map_err(|e| ForjarError::validation(format!("malformed bundle {shown}: {e}")))?;
    // A token that is missing or unreadable is absent: unsigned. A token that
    // is read but is not claims JSON is malformed, and names its file.
    let token: Option<Claims> = match token_path {
        None => None,
        Some(p) => match std::fs::read(p) {
            Err(_) => None,
            Ok(bytes) => {
                let claims = serde_json::from_slice(&bytes).map_err(|e| {
                    ForjarError::validation(format!(
                        "NOT VERIFIED: malformed token {}: {e}",
                        p.display()
                    ))
                })?;
                Some(claims)
            }
        },
    };
    // The expected repository, workflow and ref come from the flags. A flag left
    // out is empty, so only an empty claim matches it; check_signed refuses any
    // missing or mismatched claim before the freshness step can run.
    let digest = bundle.digest();
    let expect = Expect {
        digest: &digest,
        repository,
        workflow,
        default_ref: git_ref,
    };
    let reason = match check_signed(token.as_ref(), &expect) {
        Ok(()) => "claims and freshness checks are not wired yet".to_string(),
        Err(e) => match token_path {
            Some(p) if token.is_none() => format!("{} (token file {})", e.message(), p.display()),
            _ => e.message().to_string(),
        },
    };
    Err(ForjarError::validation(format!("NOT VERIFIED: {reason}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(gate: &str, rule: &'static str, outcome: Outcome) -> Row {
        Row {
            gate: gate.to_string(),
            rule,
            outcome,
        }
    }

    #[test]
    fn row_line_pass_names_the_gate_then_the_rule() {
        assert_eq!(
            row_line(&row("C1", "unit", Outcome::Pass)),
            "GATE C1 unit PASS"
        );
        assert_eq!(
            row_line(&row("C2", "lint", Outcome::Pass)),
            "GATE C2 lint PASS"
        );
    }

    #[test]
    fn row_line_fail_appends_the_reason() {
        assert_eq!(
            row_line(&row("C1", "unit", Outcome::Fail("3 red".to_string()))),
            "GATE C1 unit FAIL 3 red"
        );
        assert_eq!(
            row_line(&row("C2", "lint", Outcome::Fail("no waiver".to_string()))),
            "GATE C2 lint FAIL no waiver"
        );
    }

    #[test]
    fn row_line_not_measured_says_so_and_appends_the_reason() {
        assert_eq!(
            row_line(&row(
                "C2",
                "gen",
                Outcome::NotMeasured("no generator named")
            )),
            "GATE C2 gen NOT MEASURED no generator named"
        );
    }

    #[test]
    fn row_json_pass_has_a_null_reason() {
        let v = row_json(&row("C1", "unit", Outcome::Pass));
        assert_eq!(v["gate"], "C1");
        assert_eq!(v["rule"], "unit");
        assert_eq!(v["result"], "pass");
        assert!(v["reason"].is_null());
    }

    #[test]
    fn row_json_fail_and_not_measured_carry_their_reason() {
        let f = row_json(&row("C1", "unit", Outcome::Fail("3 red".to_string())));
        assert_eq!(f["gate"], "C1");
        assert_eq!(f["result"], "fail");
        assert_eq!(f["reason"], "3 red");
        let n = row_json(&row(
            "C2",
            "gen",
            Outcome::NotMeasured("no generator named"),
        ));
        assert_eq!(n["rule"], "gen");
        assert_eq!(n["result"], "not_measured");
        assert_eq!(n["reason"], "no generator named");
    }
}
