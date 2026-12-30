//! The pmcp tool adapter forjar serves over stdio (paiml/forjar#375).
//!
//! # Why forjar owns this and pforge does not
//!
//! `forjar mcp --schema` published `annotations.readOnlyHint` for every tool.
//! The running server published nothing. Measured on 1.24.0 over real stdio,
//! the key set of every one of the twelve tool objects was exactly
//! `['description', 'inputSchema', 'name']` — no `annotations`.
//!
//! The discard point is three layers down and none of them is forjar's:
//! `pforge_config::ToolDef::Native` carries no annotations field, and
//! `pforge_runtime`'s own `PforgeToolAdapter::metadata()` returns a bare
//! `pmcp::types::ToolInfo::new(..)`, which hard-sets `output_schema: None,
//! annotations: None`. Both are byte-identical in pforge 0.2.1, so a version
//! bump fixes nothing. The wire type is willing — pmcp caches `metadata()`
//! verbatim at build time and serialises it whole — so the fix is to hand pmcp
//! a `ToolInfo` forjar filled in.
//!
//! That matters more than a missing field. `Effects::ReadOnly` means "safe for
//! an agent to call unattended", and the argument for it is that an agent
//! consults the hint before deciding it needs a human. It could not: the field
//! was never sent. Six test files asserted `readOnlyHint` and every one of them
//! read `export_schema()` or `mcp --schema`; the single suite that drove real
//! `tools/list` asserted only `name` and `inputSchema`. Agreement between two
//! non-wire surfaces cannot falsify what goes over the wire.
//!
//! # Why `outputSchema` is NOT published, though the same line dropped it
//!
//! It looks free and it is not. MCP 2025-06-18 — the revision this server
//! negotiates, measured — makes an output schema a PROMISE: *"If an output
//! schema is provided: Servers MUST provide structured results that conform to
//! this output schema."* This server cannot keep it: measured on pmcp 1.20 and
//! unchanged on 2.27, `handle_call_tool` builds
//! `CallToolResult::new(vec![Content::Text { .. }])` and attaches
//! `structuredContent` only through `with_widget_enrichment`, which fires solely
//! for tools carrying ChatGPT widget `_meta`. Nothing a `ToolHandler` returns
//! reaches `structuredContent`, `TypedToolWithOutput` included.
//!
//! So a published `outputSchema` here is an unkeepable promise, and clients
//! enforce it. Driven against this binary with the OFFICIAL MCP TypeScript SDK
//! client (`@modelcontextprotocol/sdk` 1.30.0), which caches each tool's output
//! schema at `listTools()` and checks it on every call:
//!
//! ```text
//!   with `info.output_schema = Some(..)`:
//!     McpError -32600: Tool forjar_validate has an output schema but did not
//!                      return structured content
//!   without it:
//!     content: [{ type: "text", text: "{"valid":true,…}" }], isError: false
//! ```
//!
//! Every `tools/call` failed, on all twelve tools, for the most widely deployed
//! client stack there is — a strictly worse outcome than the missing hint #375
//! was opened for, which at least failed SAFE. `readOnlyHint` carries no such
//! obligation, which is why it is published and this is not.
//! `falsification_mcp_publishes_readonly_hint_over_stdio` asserts the pairing
//! rather than the absence, so the day pmcp can fill `structuredContent` the
//! schema goes back in and the test says so.
//!
//! # How a call reaches its verb
//!
//! Through `verb::dispatch`, like every other interface, so the caller check is
//! not repeated here: this interface says who calls. A verb builds a tokio runtime
//! of its own, and starting one inside [`handle`] would panic with "Cannot start
//! a runtime from within a runtime", so [`run`] gives the call a thread of its own
//! and waits for it. `falsification_mcp_publishes_readonly_hint_over_stdio` dispatches
//! every advertised tool for exactly this reason: an adapter without that thread
//! would satisfy every annotation assertion and serve a dead surface.
//!
//! [`handle`]: VerbToolAdapter::handle

use pmcp::types::{ToolAnnotations, ToolInfo};
use serde_json::Value;

use crate::verb::{dispatch, Caller, VerbError, VerbSpec};

/// One forjar verb, published to pmcp with the metadata pforge dropped.
pub struct VerbToolAdapter {
    /// The row itself. Name, description, schema and hint are read from it, and
    /// NEVER written here: #356 established that a hint which is published and
    /// wrong is worse than one that is absent.
    pub verb: VerbSpec,
    /// Who is calling, as far as this connection knows.
    pub caller: Option<Caller>,
}

/// Run a verb from async code, on a thread of its own: see the module header. It
/// blocks, as it always did: a call that yields is lost far more often at end of input.
pub(super) fn run(verb: VerbSpec, args: Value, caller: Option<Caller>) -> Result<Value, VerbError> {
    let call = std::thread::spawn(move || dispatch(&verb, args, caller));
    let died = |_| Err(VerbError::Failed("the verb did not finish".to_string()));
    call.join().unwrap_or_else(died)
}

/// Why a verb gave no result, in MCP's words. pmcp 2.27 sends `-32603` for every
/// failed tool call and puts the code chosen here into the error's text (measured).
fn refusal(why: &VerbError) -> pmcp::Error {
    match why {
        VerbError::NoCaller => pmcp::Error::authentication(why.to_string()),
        VerbError::InvalidInput(_) => pmcp::Error::invalid_params(why.to_string()),
        VerbError::Failed(_) => pmcp::Error::protocol_msg(why.to_string()),
    }
}

#[async_trait::async_trait]
impl pmcp::server::ToolHandler for VerbToolAdapter {
    async fn handle(&self, args: Value, _extra: pmcp::RequestHandlerExtra) -> pmcp::Result<Value> {
        run(self.verb, args, self.caller).map_err(|why| refusal(&why))
    }

    /// The tool object a connected client receives.
    ///
    /// `ToolInfo` and `ToolAnnotations` are `#[non_exhaustive]`, so this is
    /// `new()` plus field assignment rather than a struct literal.
    ///
    /// `output_schema` is deliberately left `None` — see the module header: it
    /// is a promise this server does not keep, and the official client rejects every
    /// call to a tool that makes it and does not.
    fn metadata(&self) -> Option<ToolInfo> {
        let mut info = ToolInfo::new(
            self.verb.mcp_name(),
            Some(self.verb.description.to_string()),
            (self.verb.input_schema)(),
        );
        let read_only = self.verb.effects.read_only();
        info.annotations = Some(ToolAnnotations::new().with_read_only(read_only));
        Some(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(read_only: bool) -> VerbToolAdapter {
        use crate::verb::{Access, Effects};
        VerbToolAdapter {
            verb: VerbSpec {
                name: "probe",
                description: "probe",
                effects: if read_only {
                    Effects::ReadOnly
                } else {
                    Effects::Mutating
                },
                access: Access::Caller,
                timeout_ms: 1,
                input_schema: || serde_json::json!({"type": "object"}),
                output_schema: || Value::Null,
                invoke: |_, _| panic!("the probe broke"),
            },
            caller: Some(Caller::ProgramUser),
        }
    }

    /// The code this interface gives for a verb whose input is wrong, by caller.
    async fn code_for(verb: VerbSpec, caller: Option<Caller>) -> Option<pmcp::ErrorCode> {
        use pmcp::server::ToolHandler;
        let tool = VerbToolAdapter { verb, caller };
        let extra = pmcp::RequestHandlerExtra::default();
        let answer = tool.handle(0.into(), extra).await;
        answer.err().and_then(|e| e.error_code())
    }

    /// Every tool, over this interface: no caller is refused as such, and a
    /// known one gets as far as its input.
    #[tokio::test]
    async fn no_tool_runs_without_a_caller() {
        for verb in crate::verb::verbs() {
            let nobody = code_for(verb, None).await;
            assert_eq!(nobody, Some(pmcp::ErrorCode::AUTHENTICATION_REQUIRED));
            let user = code_for(verb, Some(Caller::ProgramUser)).await;
            assert_eq!(user, Some(pmcp::ErrorCode::INVALID_PARAMS), "{verb:?}");
        }
    }

    /// A verb that does not finish is an error of its own, not a success.
    #[tokio::test]
    async fn a_verb_that_does_not_finish_is_an_error() {
        let code = code_for(adapter(true).verb, Some(Caller::ProgramUser)).await;
        assert_eq!(code, Some(pmcp::ErrorCode::INTERNAL_ERROR));
    }

    /// The metadata pforge dropped is present, and it SERIALISES under the
    /// camelCase names the MCP spec uses — `read_only_hint` reaching the wire
    /// as `read_only_hint` would be just as unreadable as not sending it.
    #[test]
    fn metadata_carries_the_hint() {
        use pmcp::server::ToolHandler;
        let info = adapter(true).metadata().expect("metadata");
        let v = serde_json::to_value(&info).expect("ToolInfo serialises");

        assert_eq!(v["annotations"]["readOnlyHint"], serde_json::json!(true));
        assert_eq!(v["name"], serde_json::json!("forjar_probe"));
    }

    /// An `outputSchema` obligates `structuredContent` under MCP 2025-06-18, and
    /// this server sends it for no tool (measured on pmcp 1.20 and again on 2.27). Publishing one made the
    /// official TypeScript client reject EVERY call with
    /// "has an output schema but did not return structured content" — so the
    /// field stays absent until the runtime can fill the promise.
    #[test]
    fn metadata_makes_no_promise_the_runtime_cannot_keep() {
        use pmcp::server::ToolHandler;
        let info = adapter(true).metadata().expect("metadata");
        let v = serde_json::to_value(&info).expect("ToolInfo serialises");

        assert!(
            v.get("outputSchema").is_none_or(serde_json::Value::is_null),
            "an outputSchema on the wire promises structuredContent that pmcp \
             2.27 does not send, and the official client refuses the call: {v}"
        );
    }

    /// The hint is a FUNCTION of the row, not a constant. A literal `true`
    /// would publish a lie the day a `Mutating` verb joins the table.
    #[test]
    fn the_hint_follows_the_argument_rather_than_a_literal() {
        use pmcp::server::ToolHandler;
        let info = adapter(false).metadata().expect("metadata");
        let v = serde_json::to_value(&info).expect("ToolInfo serialises");
        assert_eq!(v["annotations"]["readOnlyHint"], serde_json::json!(false));
    }
}
