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
/// Always returns the AST alongside any diagnostics found.
/// Even when lexical or syntax errors occur, the partially-built
/// AST is returned so that semantic analysis can still provide
/// useful results (e.g. finding the JOB statement even when
/// unsupported constructs like IF/THEN/ENDIF cause parse errors).
///
/// # Arguments
///
/// * `input` - The JCL source code to parse
///
/// # Returns
///
/// A tuple of `(JclFile, Vec<Diagnostic>)`. The file contains
/// whatever statements were successfully parsed.
pub fn parse_jcl(input: &str) -> (JclFile, Vec<Diagnostic>) {
    if input.is_empty() {
        return (
            JclFile {
                statements: Vec::new(),
                span: jcl_common::Span::point(0, 1, 1),
            },
            Vec::new(),
        );
    }

    // Phase 1: Lexical analysis
    let lexer = Lexer::new(input);
    let lex_diagnostics = lexer.diagnostics().to_vec();
    let tokens: Vec<Token> = lexer.collect();

    // Phase 2: Syntactic analysis
    let mut parser = Parser::new(tokens);
    let (file, parse_diags) = parser.parse();

    let mut all_diags = lex_diagnostics;
    all_diags.extend(parse_diags);
    (file, all_diags)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_empty_input() {
        let (file, diags) = parse_jcl("");
        assert!(diags.is_empty());
        assert!(file.statements.is_empty());
    }

    #[test]
    fn test_parse_valid_jcl() {
        let (file, diags) = parse_jcl("//MYJOB JOB\n//STEP1 EXEC\n");
        assert!(diags.is_empty(), "Expected no errors, got: {:?}", diags);
        assert_eq!(file.statements.len(), 2);
    }

    #[test]
    fn test_parse_invalid_jcl() {
        let (file, diags) = parse_jcl("//MYJOB JOB 'unclosed\n");
        // The JOB statement is still parsed from the valid prefix
        assert_eq!(file.statements.len(), 1);
        assert!(!diags.is_empty());
    }

    #[test]
    fn test_parse_comments() {
        let (file, diags) =
            parse_jcl("//MYJOB JOB\n//* This is a comment\n//STEP1 EXEC PGM=X\n");
        assert!(diags.is_empty(), "Expected no errors, got: {:?}", diags);
        assert_eq!(file.statements.len(), 3);
    }

    #[test]
    fn test_job_with_params() {
        let (file, diags) = parse_jcl("//MYJOB JOB (ACCT),'Prog',CLASS=A\n");
        assert!(diags.is_empty(), "Expected no errors, got: {:?}", diags);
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
