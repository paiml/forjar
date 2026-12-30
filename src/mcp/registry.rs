//! MCP registry, server, and schema export for forjar tools.

use pforge_runtime::HandlerRegistry;

use super::adapter::{run, VerbToolAdapter};
use crate::verb::Caller;

// ── Registry + Server ───────────────────────────────────────────────

/// Export MCP tool schemas as a JSON-serializable structure.
///
/// Each tool includes its name, description, and input/output JSON schemas
/// derived from `schemars::JsonSchema`.
pub fn export_schema() -> serde_json::Value {
    let tools: Vec<serde_json::Value> = crate::verb::verbs()
        .iter()
        .map(|v| {
            serde_json::json!({
                "name": v.mcp_name(),
                "description": v.description,
                "input_schema": (v.input_schema)(),
                "output_schema": (v.output_schema)(),
                // FVS: annotations were absent entirely, so an agent could not
                // tell a read-only verb from a mutating one. Derived from
                // `Effects` so it cannot drift from the truth.
                "annotations": { "readOnlyHint": v.effects.read_only() },
            })
        })
        .collect();

    serde_json::json!({
        "schema_version": "1.0",
        "server": "forjar-mcp",
        "version": env!("CARGO_PKG_VERSION"),
        "tool_count": tools.len(),
        "tools": tools,
    })
}

/// One verb as a pforge handler. Like every interface it goes through the
/// dispatcher: a registry handed to a library user asks it too.
struct CheckedVerb(crate::verb::VerbSpec);

#[async_trait::async_trait]
impl pforge_runtime::Handler for CheckedVerb {
    type Input = serde_json::Value;
    type Output = serde_json::Value;
    type Error = pforge_runtime::Error;

    async fn handle(&self, input: Self::Input) -> pforge_runtime::Result<Self::Output> {
        run(self.0, input, Some(Caller::ProgramUser))
            .map_err(|e| pforge_runtime::Error::Handler(e.to_string()))
    }
}

/// Build a pforge registry with one handler per verb-table row, for library
/// users. The caller is the user who started the program that asks for it.
pub fn build_registry() -> HandlerRegistry {
    let mut registry = HandlerRegistry::new();
    for v in crate::verb::verbs() {
        registry.register(v.mcp_name(), CheckedVerb(v));
    }
    registry
}

/// Build the pmcp server: one tool per verb-table row, metadata and all.
///
/// forjar#375: this used to be a `pforge_config::ForgeConfig` handed to
/// `pforge_runtime::McpServer`, and pforge's own tool adapter answered
/// `metadata()` with a bare `ToolInfo::new(..)` — which hard-sets
/// `annotations: None, output_schema: None`. So `--schema` published
/// `readOnlyHint` for all twelve tools and a connected agent received it for
/// none. Building the pmcp server here is what lets [`VerbToolAdapter`] fill
/// the annotation in.
///
/// Nothing observable was lost with `ForgeConfig`: pforge never enforced
/// `timeout_ms` for `Native` tools (its serve path applies it to `Cli` and
/// `Http` handlers only, and prints "requires handler implementation" for
/// `Native`), and the `inputSchema` it derived was already byte-identical to
/// `(v.input_schema)()`.
///
/// `(v.output_schema)()` is NOT handed over: an `outputSchema` on the wire
/// promises `structuredContent` that pmcp (1.20 and 2.27, measured) only sends for widget tools, and
/// the official MCP client rejects every call to a tool that promises it and
/// does not deliver. `--schema` still publishes it, where it documents rather
/// than promises. See the header of [`super::adapter`].
///
/// `.name("forjar-mcp")` is asserted by `e2e_mcp_stdio_t`; `.tool()` is what
/// sets the `tools` capability the same suite checks.
fn build_server() -> Result<pmcp::Server, String> {
    let mut builder = pmcp::Server::builder()
        .name("forjar-mcp")
        .version(env!("CARGO_PKG_VERSION"));

    for verb in crate::verb::verbs() {
        // Over stdio the caller is the user who started the program.
        let caller = Some(Caller::ProgramUser);
        builder = builder.tool(verb.mcp_name(), VerbToolAdapter { verb, caller });
    }

    builder
        .build()
        .map_err(|e| format!("cannot build MCP server: {e}"))
}

/// Start the forjar MCP server (stdio transport).
pub async fn serve() -> Result<(), String> {
    build_server()?
        .run_stdio()
        .await
        .map_err(|e| format!("MCP server error: {e}"))
}
