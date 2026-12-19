use super::lsp::Diagnostic;

/// Map an internal diagnostic to its LSP wire shape.
///
/// GH-210 (#208): one mapping, used by BOTH the push notification and the
/// `textDocument/diagnostic` pull report, so the two mechanisms cannot report
/// different ranges for the same finding.
pub(super) fn to_wire(d: &Diagnostic) -> serde_json::Value {
    serde_json::json!({
        "range": {
            "start": { "line": d.line, "character": d.character },
            "end": { "line": d.end_line, "character": d.end_character }
        },
        "severity": d.severity as u32,
        "source": d.source,
        "message": d.message
    })
}

pub(super) fn publish_diagnostics(uri: &str, diags: &[Diagnostic]) -> serde_json::Value {
    let lsp_diags: Vec<serde_json::Value> = diags.iter().map(to_wire).collect();
    serde_json::json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": { "uri": uri, "diagnostics": lsp_diags }
    })
}

/// Build a `RelatedFullDocumentDiagnosticReport` for a pull request.
///
/// GH-210: the answer to `textDocument/diagnostic`, which the server advertises
/// via `diagnosticProvider` and previously answered with -32601.
pub(super) fn full_report(diags: &[Diagnostic]) -> serde_json::Value {
    let items: Vec<serde_json::Value> = diags.iter().map(to_wire).collect();
    serde_json::json!({ "kind": "full", "items": items })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::lsp::DiagnosticSeverity;

    fn diag(
        (line, character): (u32, u32),
        (end_line, end_character): (u32, u32),
        severity: DiagnosticSeverity,
        message: &str,
    ) -> Diagnostic {
        Diagnostic {
            line,
            character,
            end_line,
            end_character,
            severity,
            message: message.to_string(),
            source: "forjar-lsp".to_string(),
        }
    }

    #[test]
    fn full_report_of_no_findings_is_a_full_report_with_no_items() {
        assert_eq!(
            full_report(&[]),
            serde_json::json!({ "kind": "full", "items": [] })
        );
    }

    #[test]
    fn full_report_lists_findings_in_input_order_with_their_ranges_and_severity() {
        let diags = [
            diag((7, 3), (9, 4), DiagnosticSeverity::Warning, "middle"),
            diag((12, 8), (14, 11), DiagnosticSeverity::Information, "zulu"),
            diag((2, 1), (5, 2), DiagnosticSeverity::Error, "alpha"),
        ];
        let report = full_report(&diags);
        assert_eq!(report["kind"], "full");
        let expected = serde_json::json!([
            {
                "range": {
                    "start": { "line": 7, "character": 3 },
                    "end": { "line": 9, "character": 4 }
                },
                "severity": 2,
                "source": "forjar-lsp",
                "message": "middle"
            },
            {
                "range": {
                    "start": { "line": 12, "character": 8 },
                    "end": { "line": 14, "character": 11 }
                },
                "severity": 3,
                "source": "forjar-lsp",
                "message": "zulu"
            },
            {
                "range": {
                    "start": { "line": 2, "character": 1 },
                    "end": { "line": 5, "character": 2 }
                },
                "severity": 1,
                "source": "forjar-lsp",
                "message": "alpha"
            }
        ]);
        assert_eq!(report["items"], expected);
    }

    #[test]
    fn full_report_items_equal_the_pushed_diagnostics() {
        let diags = [
            diag(
                (7, 3),
                (4, 9),
                DiagnosticSeverity::Warning,
                "later line first",
            ),
            diag(
                (2, 5),
                (2, 8),
                DiagnosticSeverity::Error,
                "earlier line second",
            ),
        ];
        let pushed = publish_diagnostics("file:///stack.yaml", &diags);
        assert_eq!(
            full_report(&diags)["items"],
            pushed["params"]["diagnostics"]
        );
    }
}
