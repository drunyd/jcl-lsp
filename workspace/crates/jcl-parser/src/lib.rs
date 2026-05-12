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
//! Each stage is independently testable. The lexer produces flat token streams;
//! the parser adds structure via recursive descent.

pub mod ast;
pub mod lexer;
pub mod parser;

pub use ast::*;
pub use lexer::{Lexer, Token, TokenKind};
pub use parser::Parser;

use jcl_common::Diagnostic;

/// Parses JCL input into an Abstract Syntax Tree.
///
/// The lexer runs first to tokenize the input, then the parser
/// builds the AST via recursive descent.
///
/// Returns `Ok(JclFile)` on success. Returns `Err(Vec<Diagnostic>)`
/// when lexical or syntax errors are encountered.
///
/// # Arguments
///
/// * `input` - The JCL source code to parse
///
/// # Returns
///
/// * `Ok(JclFile)` if parsing succeeded with no errors
/// * `Err(Vec<Diagnostic>)` if any errors were found
pub fn parse_jcl(input: &str) -> Result<JclFile, Vec<Diagnostic>> {
    if input.is_empty() {
        return Ok(JclFile {
            statements: Vec::new(),
            span: jcl_common::Span::point(0, 1, 1),
        });
    }

    // Phase 1: Lexical analysis
    let lexer = Lexer::new(input);
    let lex_diagnostics = lexer.diagnostics().to_vec();
    let tokens: Vec<Token> = lexer.collect();

    // Check for lexical errors first
    if !lex_diagnostics.is_empty() {
        return Err(lex_diagnostics);
    }

    // Phase 2: Syntactic analysis
    let mut parser = Parser::new(tokens);
    parser.parse()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_empty_input() {
        let result = parse_jcl("");
        assert!(result.is_ok());
        assert!(result.unwrap().statements.is_empty());
    }

    #[test]
    fn test_parse_valid_jcl() {
        let result = parse_jcl("//MYJOB JOB\n//STEP1 EXEC\n");
        assert!(result.is_ok(), "Expected OK, got errors: {:?}", result.err());
        let file = result.unwrap();
        assert_eq!(file.statements.len(), 2);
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
        let result =
            parse_jcl("//MYJOB JOB\n//* This is a comment\n//STEP1 EXEC PGM=X\n");
        assert!(result.is_ok(), "Expected OK, got errors: {:?}", result.err());
        let file = result.unwrap();
        assert_eq!(file.statements.len(), 3);
    }

    #[test]
    fn test_job_with_params() {
        let result = parse_jcl("//MYJOB JOB (ACCT),'Prog',CLASS=A\n");
        assert!(result.is_ok(), "Expected OK, got: {:?}", result.err());
        let file = result.unwrap();
        assert_eq!(file.statements.len(), 1);

        match &file.statements[0] {
            Statement::Job(job) => {
                assert_eq!(job.name.as_deref(), Some("MYJOB"));
                assert_eq!(job.params.len(), 3);
            }
            _ => panic!("Expected JOB statement"),
        }
    }
}
