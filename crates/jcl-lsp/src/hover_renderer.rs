//! Renders semantic [`HoverContent`] into LSP-compatible markdown.
//!
//! # Responsibilities
//!
//! This module handles presentation only:
//!
//! - Formatting structured hover data as markdown
//! - Building LSP [`Hover`] responses from rendered content
//!
//! It must NOT:
//!
//! - Contain semantic documentation knowledge
//! - Classify or interpret semantic entities
//! - Perform any semantic analysis
//!
//! # Architecture
//!
//! Markdown rendering is a transport-layer concern. The same
//! [`HoverContent`] could be rendered as HTML, plain text, or
//! JSON by a different transport.
//!
//! # Data Flow
//!
//! ```text
//! HoverContent (plain strings, no markdown)
//!     ↓
//! HoverRenderer::render_content(content) → markdown String
//!     ↓
//! Backend wraps in lsp_types::Hover response
//!     ↓
//! Editor renders hover popup
//! ```

use jcl_analyzer::hover::HoverContent;
use tower_lsp::lsp_types::{self as lspt, Position, Range};

/// Converts structured [`HoverContent`] into a markdown string.
///
/// The output is clean markdown suitable for LSP hover popups:
///
/// ```markdown
/// **Title**
///
/// Summary text...
///
/// **Details:**
/// - Detail point one
/// - Detail point two
///
/// **Examples:**
/// ```jcl
/// //EXAMPLE  JOB
/// ```
/// ```
pub fn render_content(content: &HoverContent) -> String {
    let mut md = String::new();

    // Title (bold)
    md.push_str("**");
    md.push_str(&content.title);
    md.push_str("**\n\n");

    // Summary
    md.push_str(&content.summary);
    md.push('\n');

    // Details
    if !content.details.is_empty() {
        md.push_str("\n**Details:**\n");
        for detail in &content.details {
            md.push_str("- ");
            md.push_str(detail);
            md.push('\n');
        }
    }

    // Examples
    if !content.examples.is_empty() {
        md.push_str("\n**Examples:**\n");
        md.push_str("```jcl\n");
        for example in &content.examples {
            md.push_str(example);
            md.push('\n');
        }
        md.push_str("```\n");
    }

    md
}

/// Builds an LSP [`Hover`] response from rendered markdown content
/// with a range spanning the given line (1-based).
///
/// The range is optional — `None` means the client determines
/// the highlight range.
pub fn build_hover(content: &HoverContent, line_1based: u32) -> lspt::Hover {
    let markdown = render_content(content);

    // Convert 1-based line to 0-based LSP line
    let line_0based = line_1based.saturating_sub(1);

    lspt::Hover {
        contents: lspt::HoverContents::Markup(lspt::MarkupContent {
            kind: lspt::MarkupKind::Markdown,
            value: markdown,
        }),
        range: Some(Range::new(
            Position::new(line_0based, 0),
            Position::new(line_0based, u32::MAX),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jcl_analyzer::hover::{HoverContent, HoverKind};

    fn sample_content() -> HoverContent {
        HoverContent::new(
            HoverKind::Keyword,
            "JCL Keyword: EXEC",
            "Defines an execution step.",
        )
        .with_detail("Steps execute sequentially")
        .with_detail("Must specify PGM= or PROC=")
        .with_example("//STEP1  EXEC  PGM=IEFBR14")
    }

    #[test]
    fn test_render_title_and_summary() {
        let content = HoverContent::new(HoverKind::Keyword, "Test Title", "Test summary.");
        let md = render_content(&content);
        assert!(md.contains("**Test Title**"));
        assert!(md.contains("Test summary."));
    }

    #[test]
    fn test_render_details() {
        let content = HoverContent::new(HoverKind::Keyword, "T", "S")
            .with_detail("First detail")
            .with_detail("Second detail");
        let md = render_content(&content);
        assert!(md.contains("**Details:**"));
        assert!(md.contains("- First detail"));
        assert!(md.contains("- Second detail"));
    }

    #[test]
    fn test_render_examples() {
        let content = HoverContent::new(HoverKind::Program, "T", "S")
            .with_example("//STEP1  EXEC  PGM=IEFBR14");
        let md = render_content(&content);
        assert!(md.contains("**Examples:**"));
        assert!(md.contains("```jcl"));
        assert!(md.contains("//STEP1  EXEC  PGM=IEFBR14"));
        assert!(md.contains("```"));
    }

    #[test]
    fn test_render_full_content() {
        let content = sample_content();
        let md = render_content(&content);
        assert!(md.contains("**JCL Keyword: EXEC**"));
        assert!(md.contains("Defines an execution step."));
        assert!(md.contains("**Details:**"));
        assert!(md.contains("- Steps execute sequentially"));
        assert!(md.contains("- Must specify PGM= or PROC="));
        assert!(md.contains("**Examples:**"));
        assert!(md.contains("```jcl"));
        assert!(md.contains("//STEP1  EXEC  PGM=IEFBR14"));
    }

    #[test]
    fn test_render_no_details_no_examples() {
        let content = HoverContent::new(HoverKind::Keyword, "T", "S");
        let md = render_content(&content);
        assert!(!md.contains("**Details:**"));
        assert!(!md.contains("**Examples:**"));
    }

    #[test]
    fn test_build_hover_contains_markdown() {
        let content = sample_content();
        let hover = build_hover(&content, 1);

        match &hover.contents {
            lspt::HoverContents::Markup(m) => {
                assert_eq!(m.kind, lspt::MarkupKind::Markdown);
                assert!(m.value.contains("**JCL Keyword: EXEC**"));
            }
            _ => panic!("Expected Markup content"),
        }
    }

    #[test]
    fn test_build_hover_range() {
        let content = sample_content();
        let hover = build_hover(&content, 3);

        let range = hover.range.expect("Expected range");
        assert_eq!(range.start.line, 2); // 1-based 3 → 0-based 2
        assert_eq!(range.end.character, u32::MAX);
    }

    #[test]
    fn test_build_hover_line_zero() {
        let content = sample_content();
        let hover = build_hover(&content, 0);
        let range = hover.range.expect("Expected range");
        // Saturating sub: 0 - 1 → 0
        assert_eq!(range.start.line, 0);
    }

    #[test]
    fn test_render_content_is_deterministic() {
        let content = sample_content();
        let md1 = render_content(&content);
        let md2 = render_content(&content);
        assert_eq!(md1, md2);
    }
}
