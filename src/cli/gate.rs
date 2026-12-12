//! `forjar gate verify-proof` (#2033). Fails closed: every path returns an error
//! starting `NOT VERIFIED`. The claim checks decide; the freshness check is not
//! wired, so a fully matching token still does not verify.

use super::commands::GateCmd;
use crate::core::error::ForjarError;
use crate::core::gate_comply::{report, report_exit_code, Row};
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

/// `forjar gate comply`: print the C1 report and exit with its code. A run that
/// evaluates nothing (no target, unknown gate, no gates, unreadable config)
/// exits 2 with the reason on stderr.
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

fn comply_rows(gate: Option<&str>, all: bool, file: &Path) -> Result<Vec<Row>, String> {
    if gate.is_none() && !all {
        return Err("name a gate or pass --all".to_string());
    }
    let config = crate::core::parser::parse_config_file(file)?;
    let rows = report(&config, gate).map_err(|e| e.message().to_string())?;
    if rows.is_empty() {
        return Err("no gates to evaluate".to_string());
    }
    Ok(rows)
}

fn row_line(r: &Row) -> String {
    match &r.result {
        Ok(()) => format!("GATE {} {} PASS", r.gate, r.rule),
        Err(reason) => format!("GATE {} {} FAIL {reason}", r.gate, r.rule),
    }
}

fn row_json(r: &Row) -> serde_json::Value {
    serde_json::json!({
        "gate": r.gate,
        "rule": r.rule,
        "result": if r.result.is_ok() { "pass" } else { "fail" },
        "reason": r.result.as_ref().err(),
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
