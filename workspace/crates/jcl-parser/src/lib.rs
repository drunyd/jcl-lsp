//! JCL parser crate.
//!
//! Responsible for tokenizing and parsing JCL source code.
//!
//! ## Design Notes
//!
//! The parser is designed to be:
//! - **Stateless**: No global state, all context passed explicitly
//! - **Error-resilient**: Continues parsing after errors when possible
//!
//! ## Architecture
//!
//! The parsing pipeline:
//!
//! ```text
//! Input → Lexer (character tokenization) → Parser (grammar validation) → AST
//! ```
//!
//! Currently only the Lexer stage is implemented. The Parser stage
//! performs grammar-level validation on the token stream.

pub mod lexer;
pub use lexer::{Lexer, Token, TokenKind};

use jcl_common::Diagnostic;

/// Parses JCL input and returns any diagnostics found.
///
/// The lexer runs first to tokenize the input, then the parser
/// validates the token stream.
///
/// Currently, only lexer diagnostics are returned. Parser-level
/// validation will be added as the grammar is implemented.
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

    // Lexer does all tokenization in its constructor
    let mut lexer = Lexer::new(input);

    // Consume the token iterator to force full tokenization
    // (already happens in new(), but this makes it explicit)
    for _ in lexer.by_ref() {}

    let diagnostics = lexer.diagnostics().to_vec();

    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(diagnostics)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_empty_input() {
        assert!(parse_jcl("").is_ok());
    }

    #[test]
    fn test_parse_valid_jcl() {
        assert!(parse_jcl("//MYJOB JOB\n//STEP1 EXEC\n").is_ok());
    }

    #[test]
    fn test_parse_invalid_jcl() {
        let result = parse_jcl("//MYJOB JOB 'unclosed\n");
        assert!(result.is_err());
        let diags = result.unwrap_err();
        assert!(!diags.is_empty());
    }

    #[test]
    fn test_parse_comments() {
        assert!(parse_jcl("//MYJOB JOB\n//* This is a comment\n//STEP1 EXEC PGM=X\n").is_ok());
    }
}
