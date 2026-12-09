//! Convert text diagrams to ASCII/Unicode character art.
//!
//! Mermaid flowcharts, sequence diagrams and class diagrams go in;
//! character art suitable for terminals and plain-text docs comes out.
//! Self-contained Rust workspace, no runtime dependencies; the
//! `diagram-ascii` CLI and the `diagram-ascii-mcp` MCP server are thin
//! entry points over this crate.
//!
//! This crate is the workspace's composition root: it owns format
//! detection, the frontend registry and the pipeline orchestration —
//! `source → parse → Diagram (IR) → layout::build → Layout →
//! render::paint → String`, orchestrated by [`render_string`]. The bounded
//! contexts live in their own crates: [`diagram`] (shared IR + frontend
//! contract), [`mermaid`] (the first frontend), [`layout`] (geometry) and
//! [`render`] (painting). New input formats are new frontend crates
//! implementing [`diagram::Frontend`] and a [`Format`] arm; format-specific
//! types never leak past that boundary.
//!
//! Malformed input returns [`error::ParseError`] with a 1-based line/col
//! position; recoverable problems are collected in [`error::Warnings`]
//! instead.

pub use diagram;
pub use diagram::error;
pub use layout;
pub use render;

use diagram::error::{ParseError, Warnings};
use diagram::{Diagram, Frontend, ParseOpts};
use mermaid::Mermaid;

/// An input format this binary can parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Mermaid: `flowchart`/`graph`, `sequenceDiagram`, or `classDiagram`.
    Mermaid,
}

/// Claim the input by its first significant line.
///
/// A source is mermaid if its first significant line (see
/// [`diagram::first_significant_line`]) matches a mermaid header.
pub fn detect(src: &str) -> Option<Format> {
    let first = diagram::first_significant_line(src)?;
    if Mermaid.claims(first) {
        Some(Format::Mermaid)
    } else {
        None
    }
}

/// Parse `src` into the shared [`Diagram`] IR.
///
/// When `format` is `None`, [`detect`] sniffs it from the first significant
/// line; if nothing claims the source the error names the supported
/// headers.
///
/// # Errors
///
/// Returns [`ParseError`] with 1-based line/col on malformed input.
/// Recoverable problems become `warnings` entries instead.
pub fn parse(
    src: &str,
    format: Option<Format>,
    opts: &ParseOpts,
    warnings: &mut Warnings,
) -> Result<Diagram, ParseError> {
    let f = format.or_else(|| detect(src)).ok_or_else(|| {
        ParseError::new(
            1,
            1,
            "unrecognized diagram format; supported: mermaid ('flowchart ...', 'sequenceDiagram' or 'classDiagram')",
        )
    })?;
    match f {
        Format::Mermaid => Mermaid.parse(src, opts, warnings),
    }
}

/// End-to-end options for [`render_string`].
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Plain ASCII charset instead of Unicode box drawing.
    pub ascii: bool,
    /// Wrap all labels at this display width.
    pub wrap: Option<usize>,
    /// Downgrade recoverable parse errors to warnings.
    pub lenient: bool,
    /// Override the flowchart direction.
    pub direction: Option<diagram::Direction>,
}

/// Parse, lay out and render `src` to an ASCII/Unicode string.
///
/// Runs the full pipeline — parse, layout, paint — measuring all text
/// by display width, so CJK and wide characters stay aligned. Warnings
/// from parsing and layout are appended to `warnings`; printing the
/// result (and the warnings) is the caller's job.
///
/// # Errors
///
/// Returns [`ParseError`] with a 1-based line/col position on
/// malformed input. Recoverable problems become `warnings` entries
/// instead — or hard errors unless [`Options::lenient`] is set.
///
/// # Examples
///
/// ```
/// use pipeline::{render_string, Options};
/// use pipeline::error::Warnings;
///
/// let mut warnings = Warnings::default();
/// let art = render_string("flowchart TD\n  A --> B", &Options::default(), &mut warnings)?;
/// assert!(art.contains('A') && art.contains('B'));
/// # Ok::<(), pipeline::error::ParseError>(())
/// ```
pub fn render_string(src: &str, opts: &Options, warnings: &mut Warnings) -> Result<String, ParseError> {
    let diagram = parse(src, None, &ParseOpts { lenient: opts.lenient }, warnings)?;
    if opts.direction.is_some() && matches!(diagram.body, diagram::DiagramBody::Seq(_)) {
        warnings.push("--direction only applies to flowcharts; ignoring".to_string());
    }
    let diagram = apply_direction(diagram, opts.direction);
    let layout = layout::build(&diagram, &layout::LayoutOpts { wrap: opts.wrap }, warnings);
    Ok(render::paint(&layout, &render::RenderOpts { ascii: opts.ascii }))
}

fn apply_direction(d: Diagram, dir: Option<diagram::Direction>) -> Diagram {
    let mut d = d;
    if let Some(dir) = dir
        && let diagram::DiagramBody::Flow(fd) = &mut d.body {
            fd.direction = dir;
        }
    d
}
