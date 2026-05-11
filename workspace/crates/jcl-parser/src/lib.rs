//! JCL parser crate.
//!
//! Responsible for tokenizing and parsing JCL source code.
//!
//! ## Design Notes
//!
//! The parser is designed to be:
//! - **Stateless**: No global state, all context passed explicitly
//! - **Error-resilient**: Continues parsing after errors when possible
//! - **Alloc-free paths**: Hot paths avoid allocation where possible

use jcl_common::{Diagnostic, Span};

/// Parses JCL input and returns any diagnostics found.
///
/// Currently a minimal implementation that accepts empty input
/// and rejects non-empty input as a placeholder.
///
/// # Arguments
///
/// * `input` - The JCL source code to parse
///
/// # Returns
///
/// * `Ok(())` if parsing succeeded with no errors
/// * `Err(Vec<Diagnostic>)` if any errors were found
pub fn parse_jcl(input: &str) -> Result<(), Vec<Diagnostic>> {
    if input.is_empty() {
        return Ok(());
    }

    let mut errors = Vec::new();

    // Simple placeholder: reject any non-empty input
    // TODO: Implement actual JCL parser
    errors.push(Diagnostic::error(
        Span::new(0, 1, 1, input.len() as u32),
        "Parser not yet implemented: only empty input is accepted",
    ));

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_empty_input() {
        // Empty input should succeed
        assert!(parse_jcl("").is_ok());
    }

    #[test]
    fn test_parse_non_empty_input() {
        // Non-empty input should fail with placeholder error
        let result = parse_jcl("/*TEST");
        assert!(result.is_err());
        let errors = result.unwrap_err();
        assert!(!errors.is_empty());
    }
}