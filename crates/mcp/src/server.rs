//! MCP server: exposes diagram rendering as a tool over stdio.
//!
//! Speaks the Model Context Protocol (JSON-RPC 2.0, newline-delimited) on
//! stdin/stdout, so MCP clients can render diagrams without shelling out to
//! the CLI. Register it with a client, either from this repository (always
//! current; cargo resolves the manifest from its working directory) or via a
//! cargo-installed binary (works from any directory):
//!
//! ```sh
//! claude mcp add diagram-ascii -- cargo run -q -p diagram-ascii-mcp
//! cargo install --path crates/mcp
//! claude mcp add diagram-ascii -- diagram-ascii-mcp
//! ```
//!
//! cargo's own build chatter goes to stderr, keeping stdout protocol-only.
//!
//! How a request flows through the crate:
//!
//! ```text
//!                            ┌──────┐
//!                            │main()│
//!                            └──────┘
//!                                └──┐
//!                                   ▼
//!                         ┌───────────────────┐
//!                         │server::run (tokio)│
//!                         └───────────────────┘
//!                                  ┌┘ serve(stdio())
//!                                  ▼
//!                       ┌────────────────────┐
//!                       │DiagramServer (rmcp)│
//!                       └────────────────────┘
//!         ┌──────────────▲                 ┌┘ tools/call render_diagram
//!         │                                ▼
//!         │                         ┌────────────┐
//!         │                         │RenderParams│
//!         │                         └────────────┘
//!         │                                └──────────┐
//!         │                                           ▼
//!         │                                 ┌──────────────────┐
//!         │                                 │render_tool_result│
//!         │                                 └──────────────────┘
//!         │                                           └─────────┐ Options, source
//!         │                                                     ▼
//!         │                                         ┌───────────────────────┐
//!         │                                         │pipeline::render_string│
//!         │                                         └───────────────────────┘
//!         │ JSON-RPC 2.0 over stdio                  │ art, warnings       └───┐ ParseError
//!         │                                          ▼                         ▼
//!         │                                  ┌──────────────┐   ┌─────────────────────────────┐
//!         │                                  │CallToolResult│   │tool error (1-based line/col)│
//!         │                                  └──────────────┘   └─────────────────────────────┘
//!         └──────────────────────────────┐   ┌───────┘                         │
//!                                        │   ▼    ▼────────────────────────────┘
//!                                       ┌──────────┐
//!                                       │MCP client│
//!                                       └──────────┘
//! ```
//!
//! Diagnostics go to stderr, which MCP clients treat as server logs —
//! stdout carries only protocol traffic. Exit codes: 0 clean shutdown
//! (client disconnected), 2 server error.

use std::process::ExitCode;

use pipeline::diagram::Direction;
use pipeline::error::Warnings;
use pipeline::{Options, render_string};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, ContentBlock, ErrorData, Implementation, ServerCapabilities, ServerConfig,
};
use rmcp::schemars::JsonSchema;
use rmcp::serde::Deserialize;
use rmcp::transport::stdio;
use rmcp::{ServerHandler, ServiceExt, tool, tool_handler, tool_router};

/// Parameters of the [`DiagramServer::render_diagram`] tool.
#[derive(Debug, Deserialize, JsonSchema)]
struct RenderParams {
    /// Mermaid source to render: `flowchart`, `sequenceDiagram` or
    /// `classDiagram`.
    source: String,
    /// Render plain ASCII (`- | + v ^ < >`) instead of Unicode box drawing.
    #[serde(default)]
    ascii: bool,
    /// Wrap labels at this display width.
    #[serde(default)]
    wrap: Option<usize>,
    /// Downgrade recoverable parse errors to warnings instead of failing.
    #[serde(default)]
    lenient: bool,
    /// Override the flowchart direction: `td`, `tb`, `lr`, `rl` or `bt`.
    #[serde(default)]
    direction: Option<Dir>,
    /// Choose `raw` character art or a `markdown` fenced text block.
    #[serde(default)]
    format: OutputFormat,
    /// Single-line prefix for each output line, including any Markdown fences.
    #[serde(default)]
    line_prefix: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum OutputFormat {
    #[default]
    Raw,
    Markdown,
}

/// Flowchart direction, spelled like the mermaid keywords.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Dir {
    Td,
    Tb,
    Lr,
    Rl,
    Bt,
}

impl From<Dir> for Direction {
    fn from(d: Dir) -> Self {
        match d {
            // Mermaid's `TB` is the same direction as `TD`.
            Dir::Td | Dir::Tb => Direction::Td,
            Dir::Lr => Direction::Lr,
            Dir::Rl => Direction::Rl,
            Dir::Bt => Direction::Bt,
        }
    }
}

/// The diagram-ascii MCP server: renders mermaid diagrams to character art.
#[derive(Clone, Copy, Debug, Default)]
pub struct DiagramServer;

#[tool_router]
impl DiagramServer {
    /// A server advertising the [`render_diagram`](Self::render_diagram) tool.
    pub fn new() -> Self {
        Self
    }

    /// Render mermaid source as ASCII/Unicode character art.
    #[tool(description = "Render a text diagram as ASCII/Unicode character art. \
        `source` is Mermaid: a `flowchart`/`graph`, `sequenceDiagram`, or `classDiagram` \
        document. The result is monospace character art for terminals, code comments and \
        plain-text docs. Options: `ascii` for plain-ASCII output, `wrap` for label wrapping, \
        `lenient` to downgrade recoverable errors to warnings, `direction` to force the \
        flowchart direction. Use `format: markdown` for a fenced text block and \
        `line_prefix` for indentation or comment markers on every output line. The first \
        content block is the paste-ready snippet. Malformed source returns a tool error \
        naming the 1-based line/column, so you can fix the source and retry.")]
    fn render_diagram(
        &self,
        Parameters(params): Parameters<RenderParams>,
    ) -> Result<CallToolResult, ErrorData> {
        render_tool_result(params)
    }
}

#[tool_handler]
impl ServerHandler for DiagramServer {
    fn get_info(&self) -> ServerConfig {
        // Not `Implementation::from_build_env()`: it expands inside the rmcp
        // crate, so it reports rmcp's own name and version.
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("diagram-ascii", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "Render Mermaid diagrams (flowchart, sequenceDiagram, classDiagram) as \
                 ASCII/Unicode character art with the render_diagram tool.",
            )
    }
}

/// Run the pipeline on `params` and package the outcome as a tool result.
///
/// A malformed diagram is a tool-level error (not a protocol error): the
/// request was valid, and the caller — typically a model — should see the
/// 1-based line/col so it can fix the source.
fn render_tool_result(params: RenderParams) -> Result<CallToolResult, ErrorData> {
    if params.line_prefix.contains(['\r', '\n']) {
        return Ok(CallToolResult::error(vec![ContentBlock::text(
            "line_prefix must be a single line",
        )]));
    }
    let opts = Options {
        ascii: params.ascii,
        wrap: params.wrap,
        lenient: params.lenient,
        direction: params.direction.map(Direction::from),
    };
    let mut warnings = Warnings::default();
    match render_string(&params.source, &opts, &mut warnings) {
        Ok(art) => {
            // The art is the first block so clients that show only one block
            // still get the diagram; warnings trail as their own blocks.
            let snippet = format_snippet(art, params.format, &params.line_prefix);
            let mut content = vec![ContentBlock::text(snippet)];
            content.extend(
                warnings.iter().map(|w| ContentBlock::text(format!("warning: {w}"))),
            );
            Ok(CallToolResult::success(content))
        }
        Err(e) => Ok(CallToolResult::error(vec![ContentBlock::text(format!(
            "parse error: {e}"
        ))])),
    }
}

fn format_snippet(mut art: String, format: OutputFormat, line_prefix: &str) -> String {
    if matches!(format, OutputFormat::Markdown) {
        // A run of backticks in the art must never close the fence.
        let longest_run = art.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat(3.max(longest_run + 1));
        if !art.is_empty() && !art.ends_with('\n') {
            art.push('\n');
        }
        art = format!("{fence}text\n{art}{fence}");
    }
    if line_prefix.is_empty() {
        return art;
    }

    let mut snippet = String::new();
    for line in art.split_inclusive('\n') {
        snippet.push_str(line_prefix);
        snippet.push_str(line);
    }
    snippet
}

/// Serve the MCP protocol on stdio until the client disconnects.
#[tokio::main]
pub async fn run() -> ExitCode {
    let service = match DiagramServer::new().serve(stdio()).await {
        Ok(service) => service,
        Err(e) => {
            eprintln!("error: cannot start mcp server: {e}");
            return ExitCode::from(2);
        }
    };
    match service.waiting().await {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: mcp server crashed: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(params: RenderParams) -> CallToolResult {
        render_tool_result(params).expect("render_tool_result is infallible")
    }

    fn params(source: &str) -> RenderParams {
        RenderParams {
            source: source.to_string(),
            ascii: false,
            wrap: None,
            lenient: false,
            direction: None,
            format: OutputFormat::Raw,
            line_prefix: String::new(),
        }
    }

    #[test]
    fn markdown_fence_is_longer_than_backtick_runs_in_art() {
        let art = "  ````\n\nA\n";
        assert_eq!(
            format_snippet(art.into(), OutputFormat::Markdown, "/// "),
            "/// `````text\n///   ````\n/// \n/// A\n/// `````"
        );
    }

    // A flowchart must come back as character art in the first content block.
    #[test]
    fn renders_flowchart_to_character_art() {
        let result = render(params("flowchart TD\nA --> B\n"));
        assert_eq!(result.is_error, Some(false));
        let text = result.content[0].as_text().unwrap().text.as_str();
        assert!(text.contains('A') && text.contains('B'), "{text}");
    }

    // Malformed source is a tool-level error carrying the 1-based position,
    // so a caller can fix the diagram and retry.
    #[test]
    fn parse_error_becomes_tool_error_with_position() {
        let result = render(params("flowchart TD\nA -->\n"));
        assert_eq!(result.is_error, Some(true));
        let text = result.content[0].as_text().unwrap().text.as_str();
        assert!(text.contains("line 2"), "{text}");
    }

    // `ascii: true` must reach the renderer and switch charsets.
    #[test]
    fn ascii_option_switches_charset() {
        let mut p = params("flowchart TD\nA --> B\n");
        p.ascii = true;
        let text = render(p).content[0].as_text().unwrap().text.clone();
        assert!(text.contains("+-+"), "{text}");
    }

    // With `lenient`, recoverable problems arrive as warning blocks after
    // the art, mirroring the CLI's stderr.
    #[test]
    fn warnings_trail_the_art_as_separate_blocks() {
        let mut p = params("flowchart TD\nA ?? garbage\nA --> B\n");
        p.lenient = true;
        let result = render(p);
        assert_eq!(result.is_error, Some(false));
        assert!(result.content.len() >= 2, "{} blocks", result.content.len());
        assert!(result.content[1].as_text().unwrap().text.starts_with("warning:"));
    }

    // Mermaid's `TB` normalizes to the IR's `Td`, per the parser's rule.
    #[test]
    fn direction_tb_normalizes_to_td() {
        assert_eq!(Direction::from(Dir::Tb), Direction::Td);
        assert_eq!(Direction::from(Dir::Td), Direction::Td);
        assert_eq!(Direction::from(Dir::Lr), Direction::Lr);
        assert_eq!(Direction::from(Dir::Rl), Direction::Rl);
        assert_eq!(Direction::from(Dir::Bt), Direction::Bt);
    }
}
