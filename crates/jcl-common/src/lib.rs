//! Common types shared across JCL LSP crates.
//!
//! This crate provides foundational data structures used by:
//! - `jcl-parser`: for reporting syntax errors
//! - `jcl-analyzer`: for semantic diagnostics
//! - `jcl-lsp`: for LSP protocol messages
//!
//! By centralizing these types, we ensure consistency and reduce
//! duplication across the workspace.

/// Represents a span of text in source code.
///
/// Used to track location information for diagnostics, AST nodes,
/// and other elements that need source position tracking.
///
/// Note: Line and column numbers are 1-indexed to match editor conventions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// Zero-based byte offset from start of source
    pub offset: u32,
    /// 1-based line number
    pub line: u32,
    /// 1-based column number
    pub column: u32,
    /// Length in bytes
    pub length: u32,
}

impl Span {
    /// Creates a new span with the given parameters.
    pub const fn new(offset: u32, line: u32, column: u32, length: u32) -> Self {
        Self {
            offset,
            line,
            column,
            length,
        }
    }

    /// Creates a zero-length span at the given position.
    pub const fn point(offset: u32, line: u32, column: u32) -> Self {
        Self {
            offset,
            line,
            column,
            length: 0,
        }
    }

    /// Returns true if the given (1-based line, 1-based column) position
    /// falls within this span.
    ///
    /// This is a single-line containment check — it correctly handles
    /// single-line spans (the common case for JCL tokens). For multi-line
    /// spans, use offset-based comparison instead.
    ///
    /// Position is inclusive on the left, exclusive on the right:
    /// `column ∈ [self.column, self.column + self.length)`.
    pub fn contains(&self, line: u32, column: u32) -> bool {
        self.line == line
            && self.column <= column
            && column < self.column + self.length
    }
}

/// Severity level for diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
}

/// A diagnostic message with location information.
///
/// Diagnostics represent errors, warnings, or other information
/// generated during parsing or analysis.
///
/// ## Source Tracking
///
/// Each diagnostic carries a `source` field that identifies which
/// stage produced it:
/// - `"jcl-syntax"`: Lexical or syntax errors from the parser
/// - `"jcl-semantic"`: Semantic issues from the analyzer
///
/// This allows editors (via LSP) to filter or style diagnostics
/// based on their origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Location in source code
    pub span: Span,
    /// Severity level
    pub severity: Severity,
    /// Human-readable message
    pub message: String,
    /// Optional error code for filtering/categorization
    pub code: Option<&'static str>,
    /// Source stage: "jcl-syntax" for parser, "jcl-semantic" for analyzer
    pub source: &'static str,
}

impl Diagnostic {
    /// Creates a new error diagnostic.
    pub fn error(span: Span, message: impl Into<String>) -> Self {
        Self {
            span,
            severity: Severity::Error,
            message: message.into(),
            code: None,
            source: "jcl",
        }
    }

    /// Creates a new warning diagnostic.
    pub fn warning(span: Span, message: impl Into<String>) -> Self {
        Self {
            span,
            severity: Severity::Warning,
            message: message.into(),
            code: None,
            source: "jcl",
        }
    }

    /// Sets the source stage for this diagnostic.
    ///
    /// Use `"jcl-syntax"` for parser diagnostics and
    /// `"jcl-semantic"` for analyzer diagnostics.
    pub fn with_source(mut self, source: &'static str) -> Self {
        self.source = source;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_span_creation() {
        let span = Span::new(0, 1, 1, 10);
        assert_eq!(span.offset, 0);
        assert_eq!(span.line, 1);
        assert_eq!(span.column, 1);
        assert_eq!(span.length, 10);
    }

    #[test]
    fn test_span_point() {
        let span = Span::point(5, 2, 10);
        assert_eq!(span.length, 0);
    }

    #[test]
    fn test_diagnostic_error() {
        let span = Span::point(0, 1, 1);
        let diag = Diagnostic::error(span, "test error");
        assert_eq!(diag.severity, Severity::Error);
        assert_eq!(diag.message, "test error");
        assert!(diag.code.is_none());
    }
}