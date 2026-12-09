//! Error and warning types shared across the pipeline.
//!
//! [`ParseError`] aborts with a positioned message; [`Warnings`]
//! accumulates recoverable diagnostics the caller chooses to print.

use std::fmt;

/// A parse error with 1-based line/column position in the source text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// 1-based line of the offending input.
    pub line: u32,
    /// 1-based column (character offset) within `line`.
    pub col: u32,
    /// What was wrong, phrased for the diagram author.
    pub msg: String,
}

impl ParseError {
    /// Builds an error at the given 1-based position.
    pub fn new(line: u32, col: u32, msg: impl Into<String>) -> Self {
        Self { line, col, msg: msg.into() }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, col {}: {}", self.line, self.col, self.msg)
    }
}

impl std::error::Error for ParseError {}

/// Non-fatal diagnostics collected during parsing and layout.
///
/// The CLI prints these to stderr; stdout stays pipe-clean. Recoverable
/// parse errors become warnings here rather than `ParseError` when
/// lenient mode is on. Access goes through methods — the message list
/// is deliberately private (see the newtype convention in CLAUDE.md).
#[derive(Debug, Default, Clone)]
pub struct Warnings(Vec<String>);

impl Warnings {
    /// Appends a message.
    pub fn push(&mut self, msg: impl Into<String>) {
        self.0.push(msg.into());
    }

    /// True when nothing was collected.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Iterates the messages in collection order.
    pub fn iter(&self) -> impl Iterator<Item = &String> {
        self.0.iter()
    }

    /// Consumes the accumulator, returning the messages in collection order.
    pub fn into_vec(self) -> Vec<String> {
        self.0
    }
}
