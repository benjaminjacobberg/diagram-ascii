//! Mermaid frontend: header sniffing between flowchart, sequence and class
//! syntax.
//!
//! [`Mermaid`] claims the source from its first significant line, then
//! dispatches to the matching scanner: `flow` (on top of `lexer`) for
//! flowcharts, `seq` for sequence diagrams, `class` for class diagrams.

pub mod class;
pub mod flow;
pub mod lexer;
pub mod seq;

use diagram::error::{ParseError, Warnings};
use diagram::{Diagram, Frontend, ParseOpts};

/// The mermaid frontend: `flowchart`/`graph`, `sequenceDiagram` and
/// `classDiagram` share one claim check and dispatch on the header.
pub struct Mermaid;

impl Frontend for Mermaid {
    type Output = Diagram;

    fn claims(&self, first: &str) -> bool {
        first.starts_with("sequenceDiagram")
            || first.starts_with("classDiagram")
            || first.starts_with("flowchart")
            || first == "graph"
            || first.starts_with("graph ")
    }

    fn parse(
        &self,
        src: &str,
        opts: &ParseOpts,
        warnings: &mut Warnings,
    ) -> Result<Diagram, ParseError> {
        let first = diagram::first_significant_line(src).unwrap_or("");
        if first.starts_with("sequenceDiagram") {
            seq::parse_seq(src, opts.lenient, warnings).map(Into::into)
        } else if first.starts_with("classDiagram") {
            class::parse_class(src, opts.lenient, warnings).map(Into::into)
        } else {
            let toks = lexer::tokenize(src)?;
            flow::parse_flow(&toks, opts.lenient, warnings).map(Into::into)
        }
    }
}
