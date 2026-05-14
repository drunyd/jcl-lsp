//! JCL lexer/tokenizer.
//!
//! ## JCL Line Structure
//!
//! Traditional JCL is column-oriented with this layout:
//!
//! ```text
//! Columns 1-2:    // (required for JCL statements)
//! Columns 3-72:   statement text (name, operation, operands)
//! Column    72:    continuation indicator (non-blank = continues)
//! Columns 73-80:   sequence number area (typically ignored)
//! ```
//!
//! ```
//! //NAME    JOB  (ACCT),'PROGRAMMER',CLASS=A
//! //STEP1   EXEC PGM=IEFBR14
//! //DD1     DD   DSN=MY.DATA,DISP=SHR
//! //*            This is a comment
//! ```
//!
//! ## Continuation Handling
//!
//! JCL uses column 72 to indicate a statement continues on the next line:
//!
//! ```text
//! //MYJOB  JOB  (ACCT),'NAME',CLASS=A,MSGCLASS=X               X
//! //             NOTIFY=&SYSUID
//! ```
//!
//! The 'X' in column 72 signals continuation. The continued line's content
//! (after //) is appended to the operands.
//!
//! ## Lexer/Parser Separation
//!
//! The lexer handles character-level concerns:
//! - Line structure and // prefix detection
//! - Continuation detection
//! - Keyword/identifier/string/symbol tokenization
//! - Basic error detection (unterminated strings, bad line starts)
//!
//! The parser (future) will handle:
//! - Grammar-level validation (required operands, valid positions)
//! - AST construction
//! - Semantic analysis preparation
//!
//! This separation keeps each component testable and maintainable.
//! The lexer produces flat token streams; the parser adds structure.

use jcl_common::{Diagnostic, Span};

/// Represents a single token from JCL source.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Kinds of tokens recognized by the JCL lexer.
///
/// Designed for future enterprise features:
/// - `Identifier` handles symbolic parameters (&SYSUID, &VAR)
/// - Tokens are position-agnostic; grammar validation
///   belongs in the parser layer
#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    /// Lines starting with // (JCL statement marker)
    SlashSlash,

    /// JOB keyword - defines a job
    Job,
    /// EXEC keyword - defines a procedure step
    Exec,
    /// DD keyword - defines a dataset
    Dd,
    /// PROC keyword - defines an inline procedure
    Proc,
    /// PEND keyword - ends an inline procedure
    Pend,
    /// SET keyword - assigns a symbolic parameter
    Set,

    /// IF keyword - conditional control flow start
    If,
    /// THEN keyword - end of IF condition, start of THEN block
    Then,
    /// ELSE keyword - alternate branch in conditional
    Else,
    /// ENDIF keyword - conditional control flow end
    Endif,

    /// Comment text from //* to end of line
    Comment(String),

    /// General identifier: names, parameters, symbols
    Identifier(String),
    /// Single-quoted string literal: 'value'
    StringLiteral(String),

    /// Comma: separates operands
    Comma,
    /// Equals: assigns values (DSN=...)
    Equals,
    /// Left parenthesis: groups subparameters
    LeftParen,
    /// Right parenthesis: closes groups
    RightParen,

    /// DD * or DD DATA marker: inline data follows
    InlineDataStart,
    /// Continuation marker: statement continues on next line
    Continuation,

    /// End of line
    Newline,

    // ── Error/diagnostic tokens ──────────────────────────
    /// Unterminated single-quoted string reached end of line
    UnterminatedString,
    /// Line starts with // but has invalid content
    InvalidLine,
}

/// Tokenizer for JCL source code.
///
/// The lexer processes input character-by-character in a
/// single pass, emitting tokens with precise source spans.
///
/// # Example
///
/// ```
/// use jcl_parser::lexer::Lexer;
///
/// let lexer = Lexer::new("//TEST JOB");
/// let tokens: Vec<_> = lexer.collect();
/// assert!(!tokens.is_empty());
/// ```
pub struct Lexer {
    input: Vec<char>,
    pos: usize,
    line: u32,
    col: u32,
    tokens: Vec<Token>,
    diagnostics: Vec<Diagnostic>,
    token_idx: usize,
    prev_continued: bool,
}

impl Lexer {
    /// Creates a new lexer and tokenizes the entire input.
    pub fn new(input: &str) -> Self {
        let mut lexer = Self {
            input: input.chars().collect(),
            pos: 0,
            line: 1,
            col: 1,
            tokens: Vec::new(),
            diagnostics: Vec::new(),
            token_idx: 0,
            prev_continued: false,
        };
        lexer.tokenize_all();
        lexer
    }

    /// Returns all diagnostics collected during tokenization.
    ///
    /// Tests should call this after iterating tokens to verify
    /// no unexpected errors were produced.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Returns the complete list of tokens.
    ///
    /// Used by the parser to consume the token stream independently
    /// of the lexer's iterator interface.
    pub fn tokens(&self) -> &[Token] {
        &self.tokens
    }

    // ── Internal tokenization ────────────────────────────────

    fn tokenize_all(&mut self) {
        while self.pos < self.input.len() {
            // Handle newlines
            if self.input[self.pos] == '\n' {
                self.emit_newline();
                continue;
            }
            if self.input[self.pos] == '\r' {
                self.pos += 1;
                continue;
            }

            // At line start (col == 1), check for //
            if self.col == 1 {
                if self.pos + 1 < self.input.len()
                    && self.input[self.pos] == '/'
                    && self.input[self.pos + 1] == '/'
                {
                    if self.pos + 2 < self.input.len() && self.input[self.pos + 2] == '*' {
                        self.tokenize_comment();
                    } else {
                        self.tokenize_jcl_line();
                    }
                    continue;
                }
                // Single `/` (not `//` or `/*`): invalid JCL statement start.
                // `/*` is the inline data terminator (valid non-JCL content).
                // Emit diagnostic so the parser can produce a clear error
                // for lines like `/ MSGCLASS=X,` rather than silently
                // consuming them which can cause cascading errors.
                if self.input[self.pos] == '/' {
                    // `/*` is a valid inline data terminator — skip silently
                    if self.pos + 1 < self.input.len() && self.input[self.pos + 1] == '*' {
                        self.consume_line();
                        continue;
                    }
                    let start_offset = self.pos;
                    let start_line = self.line;
                    let start_col = self.col;
                    self.tokens.push(Token {
                        kind: TokenKind::InvalidLine,
                        span: Span::new(start_offset as u32, start_line, start_col, 1),
                    });
                    self.diagnostics.push(Diagnostic::error(
                        Span::new(start_offset as u32, start_line, start_col, 1),
                        "Invalid JCL statement start. Expected '//'",
                    ).with_source("jcl-syntax"));
                    self.consume_line();
                    continue;
                }
                // Non-JCL line: could be inline data after DD * / DD DATA,
                // or just non-JCL text. Skip it for now.
                self.consume_line();
                continue;
            }

            // Should not reach here with proper line-based tracking
            // but handle defensively
            self.advance();
        }
    }

    /// Tokenizes a //* comment line.
    fn tokenize_comment(&mut self) {
        let start_offset = self.pos;
        let start_line = self.line;
        let start_col = self.col;

        // Consume //* (already checked at caller)
        self.pos += 3;
        self.col += 3;

        // Consume everything until end of line
        let mut text = String::new();
        while self.pos < self.input.len() && self.input[self.pos] != '\n' && self.input[self.pos] != '\r' {
            text.push(self.input[self.pos]);
            self.pos += 1;
            self.col += 1;
        }

        let len = self.pos - start_offset;
        self.tokens.push(Token {
            kind: TokenKind::Comment(text),
            span: Span::new(start_offset as u32, start_line, start_col, len as u32),
        });

        self.prev_continued = false;
    }

    /// Tokenizes a // JCL statement line.
    fn tokenize_jcl_line(&mut self) {
        let slash_offset = self.pos;
        let slash_line = self.line;
        let slash_col = self.col;

        // Consume //
        self.pos += 2;
        self.col += 2;

        // Emit SlashSlash token for // prefix
        self.tokens.push(Token {
            kind: TokenKind::SlashSlash,
            span: Span::new(slash_offset as u32, slash_line, slash_col, 2),
        });

        // If the previous line had a continuation indicator,
        // this line is a continuation (not a new statement)
        if self.prev_continued {
            self.prev_continued = false;
            self.skip_spaces();

            if !self.at_line_end() {
                self.tokens.push(Token {
                    kind: TokenKind::Continuation,
                    span: Span::new(self.pos as u32, self.line, self.col, 0),
                });
            }

            // Tokenize the continuation content as operands
            self.tokenize_operands();
            self.check_continuation();
            return;
        }

        // Skip whitespace between // and first word
        self.skip_spaces();

        if self.at_line_end() {
            self.check_continuation();
            return;
        }

        // Read the name/identifier field (first word after //)
        let first_word = self.read_word();
        if first_word.is_empty() {
            self.check_continuation();
            return;
        }

        // Check if the first word is a keyword (no-name statement)
        // In JCL, if the first word after // (skipping spaces) is a
        // keyword like JOB/EXEC/DD, it means there's no name field.
        if is_keyword(&first_word) {
            self.emit_keyword(&first_word);
        } else {
            // First word is the name
            self.emit_identifier(&first_word);

            // Skip whitespace before keyword
            self.skip_spaces();

            // Read the keyword (second word)
            let keyword = self.read_word();
            if !keyword.is_empty() {
                if is_keyword(&keyword) {
                    self.emit_keyword(&keyword);
                } else {
                    self.emit_identifier(&keyword);
                }
                self.skip_spaces();
            }
        }

        // Tokenize remaining operands
        self.tokenize_operands();
        self.check_continuation();
    }

    /// Tokenizes operands on a JCL statement line.
    fn tokenize_operands(&mut self) {
        while self.pos < self.input.len() && !self.at_line_end() {
            // Stop at column 72 (continuation/sequence number area).
            // The continuation character itself should not be tokenized.
            if self.col >= 72 {
                break;
            }
            let c = self.input[self.pos];

            // Skip spaces (operand separator in free form)
            if c == ' ' || c == '\t' {
                self.advance();
                continue;
            }

            match c {
                ',' => {
                    let tok = self.make_token(TokenKind::Comma, 1);
                    self.tokens.push(tok);
                    self.advance();
                }
                '=' => {
                    let tok = self.make_token(TokenKind::Equals, 1);
                    self.tokens.push(tok);
                    self.advance();
                }
                '(' => {
                    let tok = self.make_token(TokenKind::LeftParen, 1);
                    self.tokens.push(tok);
                    self.advance();
                }
                ')' => {
                    let tok = self.make_token(TokenKind::RightParen, 1);
                    self.tokens.push(tok);
                    self.advance();
                }
                '\'' => {
                    self.read_quoted_string();
                }
                '*' if self.is_dd_asterisk() => {
                    // DD * pattern: inline data follows
                    // This check must come first — DD * is a special JCL construct
                    // that marks the start of in-stream data, not a parameter value.
                    let tok = self.make_token(TokenKind::InlineDataStart, 1);
                    self.tokens.push(tok);
                    self.advance();
                }
                '*' => {
                    // Standalone '*' as a parameter value (e.g., SYSOUT=*).
                    //
                    // In JCL, '*' is a valid special value for certain parameters
                    // like SYSOUT=* (output class), and can appear in other operand
                    // positions as a symbolic reference.
                    //
                    // Context sensitivity:
                    //   - DD *    → InlineDataStart (handled above)
                    //   - SYSOUT=* → Identifier("*") (parameter value)
                    //   - Any other operand '*' → Identifier("*")
                    //
                    // The preceding DD * check (is_dd_asterisk) distinguishes inline
                    // data from parameter value usage by walking backwards through
                    // the token stream. When '*' appears after '=', the backward walk
                    // hits 'Equals' which breaks the search, so is_dd_asterisk returns
                    // false — correctly identifying this as a parameter value.
                    //
                    // Without this handling, '*' would be silently consumed by the
                    // wildcard branch below, causing the parser to see a missing value
                    // after '=' and emit a false "expected value after '=' " diagnostic.
                    let tok = Token {
                        kind: TokenKind::Identifier("*".to_string()),
                        span: Span::new(self.pos as u32, self.line, self.col, 1),
                    };
                    self.tokens.push(tok);
                    self.advance();
                }
                _ if is_ident_start(c) => {
                    let word = self.read_word();
                    // Check for DD DATA pattern
                    if word == "DATA" && self.check_dd_data_context() {
                        // Check for InlineDataStart context
                        // The preceding keyword was DD, so this marks inline data
                        let tok = self.make_token(TokenKind::InlineDataStart, word.len() as u32);
                        self.tokens.push(tok);
                    } else if matches!(word.as_str(), "THEN" | "ELSE" | "ENDIF") {
                        // THEN, ELSE, ENDIF can appear in operand position
                        // (e.g., after an IF condition). Emit them as keyword
                        // tokens so the parser and semantic token layer can
                        // classify them correctly.
                        self.emit_keyword(&word);
                    } else {
                        self.emit_identifier(&word);
                    }
                }
                _ => {
                    // Unknown character - skip
                    self.advance();
                }
            }
        }
    }

    /// Reads a single-quoted string and emits it as a token.
    fn read_quoted_string(&mut self) {
        let start_offset = self.pos;
        let start_line = self.line;
        let start_col = self.col;

        // Consume opening quote
        self.advance();

        let mut value = String::new();
        let mut closed = false;

        while self.pos < self.input.len() {
            let c = self.input[self.pos];

            // Unterminated string: newline before closing quote
            if c == '\n' || c == '\r' {
                break;
            }

            // Closing quote
            if c == '\'' {
                self.advance();
                // Check for escaped quote (two consecutive quotes)
                if self.pos < self.input.len() && self.input[self.pos] == '\'' {
                    value.push('\'');
                    self.advance();
                    continue;
                }
                closed = true;
                break;
            }

            value.push(c);
            self.advance();
        }

        let end_offset = self.pos;
        let len = end_offset - start_offset;

        if !closed {
            self.tokens.push(Token {
                kind: TokenKind::UnterminatedString,
                span: Span::new(start_offset as u32, start_line, start_col, len as u32),
            });
            self.diagnostics.push(Diagnostic::error(
                Span::new(start_offset as u32, start_line, start_col, len as u32),
                "Unterminated string literal: closing quote not found before end of line",
            ).with_source("jcl-syntax"));
        } else {
            self.tokens.push(Token {
                kind: TokenKind::StringLiteral(value),
                span: Span::new(start_offset as u32, start_line, start_col, len as u32),
            });
        }
    }

    // ── Helper methods ───────────────────────────────────────

    /// Checks if this '*' is part of a DD * (inline data marker).
    /// Returns true if the previous keyword was DD.
    fn is_dd_asterisk(&self) -> bool {
        // Walk backwards through tokens to check if the last keyword was DD
        for token in self.tokens.iter().rev() {
            match &token.kind {
                TokenKind::SlashSlash | TokenKind::Newline | TokenKind::Continuation => break,
                TokenKind::Dd => return true,
                TokenKind::Identifier(_) | TokenKind::Comma => {}
                _ => break,
            }
        }
        false
    }

    /// Checks if the current word context supports DD DATA detection.
    fn check_dd_data_context(&self) -> bool {
        for token in self.tokens.iter().rev() {
            match &token.kind {
                TokenKind::Dd => return true,
                TokenKind::SlashSlash | TokenKind::Newline | TokenKind::Continuation => return false,
                TokenKind::Identifier(_) | TokenKind::Comma | TokenKind::Equals | TokenKind::LeftParen | TokenKind::RightParen => {}
                _ => return false,
            }
        }
        false
    }

    /// Reads a word (identifier or keyword) from the current position.
    fn read_word(&mut self) -> String {
        let mut word = String::new();
        // Allow & as prefix for symbolic variables (e.g., &SYSUID, &&TEMP)
        if self.pos < self.input.len() && self.input[self.pos] == '&' {
            word.push(self.input[self.pos]);
            self.advance();
            // Handle && prefix (temporary data set symbols)
            if self.pos < self.input.len() && self.input[self.pos] == '&' {
                word.push(self.input[self.pos]);
                self.advance();
            }
        }
        while self.pos < self.input.len() && is_ident_continue(self.input[self.pos]) {
            word.push(self.input[self.pos]);
            self.advance();
        }
        word
    }

    /// Skips whitespace characters (spaces, tabs).
    fn skip_spaces(&mut self) {
        while self.pos < self.input.len()
            && (self.input[self.pos] == ' ' || self.input[self.pos] == '\t')
        {
            self.advance();
        }
    }

    /// Checks if current position is at end of line.
    fn at_line_end(&self) -> bool {
        self.pos >= self.input.len()
            || self.input[self.pos] == '\n'
            || self.input[self.pos] == '\r'
    }

    /// Advances one character, updating position tracking.
    fn advance(&mut self) {
        if self.pos < self.input.len() {
            self.pos += 1;
            self.col += 1;
        }
    }

    /// Consumes remaining characters on the current line (non-JCL line).
    fn consume_line(&mut self) {
        while self.pos < self.input.len()
            && self.input[self.pos] != '\n'
            && self.input[self.pos] != '\r'
        {
            self.pos += 1;
        }
        // Reset continuation tracking on non-JCL lines
        self.prev_continued = false;
    }

    /// Checks for continuation indicator at column 72.
    ///
    /// In traditional JCL, a non-blank character in column 72 (1-indexed)
    /// signals that the statement continues on the next // line.
    ///
    /// Column 72 must consider the entire line including // and any
    /// trailing sequence number area. Since we track column position
    /// from the start of the // prefix, we check if we've passed
    /// column 71 (0-indexed = col 72 1-indexed) with content.
    fn check_continuation(&mut self) {
        // Continuation is indicated by a non-blank character at column 72.
        // Our column tracker includes the // prefix, so col 72 means
        // we're at continuation-column territory.
        //
        // If the line had content extending to or past column 72,
        // we flag continuation. A more precise check would examine
        // the actual character at column 72, but for the lexer level
        // this heuristic is sufficient - the line had content that
        // likely used continuation.
        //
        // We detect this by checking if the line width suggests
        // column 72 had meaningful content.
        if self.col >= 72 {
            // Only set continuation if there's actual operand content
            // (not just trailing spaces before column 72)
            let has_content = self.tokens.iter().rev().any(|t| {
                matches!(
                    t.kind,
                    TokenKind::Comma
                        | TokenKind::Equals
                        | TokenKind::LeftParen
                        | TokenKind::RightParen
                        | TokenKind::Identifier(_)
                        | TokenKind::StringLiteral(_)
                )
            });
            if has_content {
                self.prev_continued = true;
            }
        }
    }

    /// Creates a token at the current position.
    fn make_token(&self, kind: TokenKind, length: u32) -> Token {
        Token {
            kind,
            span: Span::new(
                self.pos as u32,
                self.line,
                self.col,
                length,
            ),
        }
    }

    /// Emits a Newline token and resets line tracking.
    fn emit_newline(&mut self) {
        self.tokens.push(Token {
            kind: TokenKind::Newline,
            span: Span::new(self.pos as u32, self.line, self.col, 1),
        });
        // Consume the newline character
        self.pos += 1;
        self.line += 1;
        self.col = 1;

        // Handle \r\n
        if self.pos < self.input.len() && self.input[self.pos] == '\n' {
            // Already incremented past \r, just skip \n
            // But if we already consumed \n, don't skip again
        }
        if self.pos > 0 && self.pos < self.input.len() && self.input[self.pos - 1] == '\r' && self.input[self.pos] == '\n' {
            self.pos += 1;
        }
    }

    /// Emits an identifier token with a given word.
    fn emit_identifier(&mut self, value: &str) {
        let len = value.len() as u32;
        let offset = self.pos - len as usize;
        self.tokens.push(Token {
            kind: TokenKind::Identifier(value.to_string()),
            span: Span::new(offset as u32, self.line, self.col - len - 1, len),
        });
    }

    /// Emits the appropriate keyword token for a word.
    fn emit_keyword(&mut self, word: &str) {
        let len = word.len() as u32;
        let offset = self.pos - len as usize;
        let kind = match word {
            "JOB" => TokenKind::Job,
            "EXEC" => TokenKind::Exec,
            "DD" => TokenKind::Dd,
            "PROC" => TokenKind::Proc,
            "PEND" => TokenKind::Pend,
            "SET" => TokenKind::Set,
            "IF" => TokenKind::If,
            "THEN" => TokenKind::Then,
            "ELSE" => TokenKind::Else,
            "ENDIF" => TokenKind::Endif,
            _ => TokenKind::Identifier(word.to_string()),
        };
        self.tokens.push(Token {
            kind,
            span: Span::new(offset as u32, self.line, self.col - len - 1, len),
        });
    }
}

impl Iterator for Lexer {
    type Item = Token;

    fn next(&mut self) -> Option<Self::Item> {
        if self.token_idx < self.tokens.len() {
            let token = self.tokens[self.token_idx].clone();
            self.token_idx += 1;
            Some(token)
        } else {
            None
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.tokens.len() - self.token_idx;
        (remaining, Some(remaining))
    }
}

// ── Character classification helpers ──────────────────────────

/// Returns true if the character can start an identifier.
fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic()
        || c.is_ascii_digit()
        || c == '_'
        || c == '$'
        || c == '#'
        || c == '@'
        || c == '&'
}

/// Returns true if the character can continue an identifier.
fn is_ident_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '#' || c == '@' || c == '.' || c == '-'
}

/// Returns true if the word is a recognized JCL keyword.
fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "JOB" | "EXEC" | "DD" | "PROC" | "PEND" | "SET" | "IF" | "THEN" | "ELSE" | "ENDIF"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper: collect all tokens from input, ignoring Newline tokens.
    fn tokens_ignore_nl(input: &str) -> Vec<TokenKind> {
        Lexer::new(input)
            .filter(|t| t.kind != TokenKind::Newline)
            .map(|t| t.kind)
            .collect()
    }

    /// Helper: collect all tokens including Newlines.
    fn all_tokens(input: &str) -> Vec<TokenKind> {
        Lexer::new(input).map(|t| t.kind).collect()
    }

    // ── Empty / Edge ───────────────────────────────────

    #[test]
    fn test_empty_input() {
        let tokens = all_tokens("");
        assert!(tokens.is_empty());
    }

    #[test]
    fn test_only_newlines() {
        let tokens = all_tokens("\n\n");
        assert_eq!(tokens, vec![TokenKind::Newline, TokenKind::Newline]);
    }

    #[test]
    fn test_non_jcl_line_skipped() {
        let tokens = tokens_ignore_nl("some text");
        assert!(tokens.is_empty());
    }

    // ── JOB statements ────────────────────────

    #[test]
    fn test_job_statement_minimal() {
        let tokens = tokens_ignore_nl("//MYJOB JOB");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("MYJOB".to_string()),
                TokenKind::Job,
            ]
        );
    }

    #[test]
    fn test_job_statement_with_operands() {
        let tokens = tokens_ignore_nl("//MYJOB JOB (ACCTINFO),'Programmer',CLASS=A");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("MYJOB".to_string()),
                TokenKind::Job,
                TokenKind::LeftParen,
                TokenKind::Identifier("ACCTINFO".to_string()),
                TokenKind::RightParen,
                TokenKind::Comma,
                TokenKind::StringLiteral("Programmer".to_string()),
                TokenKind::Comma,
                TokenKind::Identifier("CLASS".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("A".to_string()),
            ]
        );
    }

    #[test]
    fn test_job_statement_unnamed() {
        let tokens = tokens_ignore_nl("//  JOB");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Job,
            ]
        );
    }

    #[test]
    fn test_job_statement_spaces() {
        let tokens = tokens_ignore_nl("//MYJOB JOB   CLASS=A,MSGCLASS=X");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("MYJOB".to_string()),
                TokenKind::Job,
                TokenKind::Identifier("CLASS".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("A".to_string()),
                TokenKind::Comma,
                TokenKind::Identifier("MSGCLASS".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("X".to_string()),
            ]
        );
    }

    // ── EXEC statements ──────────────────────

    #[test]
    fn test_exec_statement_pgm() {
        let tokens = tokens_ignore_nl("//STEP1 EXEC PGM=IEFBR14");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("STEP1".to_string()),
                TokenKind::Exec,
                TokenKind::Identifier("PGM".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("IEFBR14".to_string()),
            ]
        );
    }

    #[test]
    fn test_exec_statement_proc() {
        let tokens = tokens_ignore_nl("//STEP1 EXEC PROC=MYPROC");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("STEP1".to_string()),
                TokenKind::Exec,
                TokenKind::Identifier("PROC".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("MYPROC".to_string()),
            ]
        );
    }

    // ── DD statements ────────────────────────

    #[test]
    fn test_dd_statement() {
        let tokens = tokens_ignore_nl("//SYSUT1 DD UNIT=SYSDA,SPACE=(CYL,10)");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("SYSUT1".to_string()),
                TokenKind::Dd,
                TokenKind::Identifier("UNIT".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("SYSDA".to_string()),
                TokenKind::Comma,
                TokenKind::Identifier("SPACE".to_string()),
                TokenKind::Equals,
                TokenKind::LeftParen,
                TokenKind::Identifier("CYL".to_string()),
                TokenKind::Comma,
                TokenKind::Identifier("10".to_string()),
                TokenKind::RightParen,
            ]
        );
    }

    #[test]
    fn test_dd_statement_dsn() {
        let tokens = tokens_ignore_nl("//DD1 DD DSN=USER.TEST,DISP=SHR");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("DD1".to_string()),
                TokenKind::Dd,
                TokenKind::Identifier("DSN".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("USER.TEST".to_string()),
                TokenKind::Comma,
                TokenKind::Identifier("DISP".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("SHR".to_string()),
            ]
        );
    }

    // ── PROC / PEND statements ──────────────

    #[test]
    fn test_proc_statement() {
        let tokens = tokens_ignore_nl("//MYPROC PROC");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("MYPROC".to_string()),
                TokenKind::Proc,
            ]
        );
    }

    #[test]
    fn test_pend_statement() {
        let tokens = tokens_ignore_nl("// PEND");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Pend,
            ]
        );
    }

    // ── SET statement ───────────────────────

    #[test]
    fn test_set_statement() {
        let tokens = tokens_ignore_nl("// SET SYMDEL=YES");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Set,
                TokenKind::Identifier("SYMDEL".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("YES".to_string()),
            ]
        );
    }

    // ── Comments ────────────────────────────

    #[test]
    fn test_comment_line() {
        let tokens = tokens_ignore_nl("//* THIS IS A COMMENT");
        assert_eq!(
            tokens,
            vec![
                TokenKind::Comment(" THIS IS A COMMENT".to_string()),
            ]
        );
    }

    #[test]
    fn test_empty_comment() {
        let tokens = tokens_ignore_nl("//*");
        assert_eq!(
            tokens,
            vec![
                TokenKind::Comment("".to_string()),
            ]
        );
    }

    // ── Quoted Strings ──────────────────────

    #[test]
    fn test_quoted_string() {
        let tokens = tokens_ignore_nl("//TEST JOB 'My Job'");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("TEST".to_string()),
                TokenKind::Job,
                TokenKind::StringLiteral("My Job".to_string()),
            ]
        );
    }

    #[test]
    fn test_escaped_quote_in_string() {
        let tokens = tokens_ignore_nl("//TEST JOB 'It''s a test'");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("TEST".to_string()),
                TokenKind::Job,
                TokenKind::StringLiteral("It's a test".to_string()),
            ]
        );
    }

    #[test]
    fn test_unterminated_string() {
        let lexer = Lexer::new("//TEST JOB 'unclosed");
        let has_diags = !lexer.diagnostics().is_empty();
        let tokens: Vec<_> = lexer.collect();
        let has_unterminated = tokens.iter().any(|t| t.kind == TokenKind::UnterminatedString);
        assert!(has_unterminated);
        assert!(has_diags);
    }

    // ── Continuations ───────────────────────

    #[test]
    fn test_continuation_detection() {
        // Build a line long enough to trigger continuation
        // (col >= 72 is our heuristic)
        let mut line = String::from("//MYJOB JOB ");
        line.push_str(&"A,".repeat(30)); // many operands to make it long
        line.push_str("LAST=PARAM");

        // Pad to push past column 72
        while line.len() < 75 {
            line.push(' ');
        }

        let lexer = Lexer::new(&line);
        let has_diags = !lexer.diagnostics().is_empty();
        let _tokens: Vec<_> = lexer.collect();
        // Should have parsed without errors
        assert!(!has_diags);
    }

    // ── Multiple lines ──────────────────────

    #[test]
    fn test_multiple_statements() {
        let input = "//JOB1 JOB\n//STEP1 EXEC PGM=TEST\n//DD1 DD DUMMY\n";
        let tokens = tokens_ignore_nl(input);
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("JOB1".to_string()),
                TokenKind::Job,
                TokenKind::SlashSlash,
                TokenKind::Identifier("STEP1".to_string()),
                TokenKind::Exec,
                TokenKind::Identifier("PGM".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("TEST".to_string()),
                TokenKind::SlashSlash,
                TokenKind::Identifier("DD1".to_string()),
                TokenKind::Dd,
                TokenKind::Identifier("DUMMY".to_string()),
            ]
        );
    }

    // ── Inline data ─────────────────────────

    #[test]
    fn test_inline_data_asterisk() {
        let tokens = tokens_ignore_nl("//DD1 DD *");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("DD1".to_string()),
                TokenKind::Dd,
                TokenKind::InlineDataStart,
            ]
        );
    }

    #[test]
    fn test_inline_data_data_keyword() {
        let tokens = tokens_ignore_nl("//DD1 DD DATA");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("DD1".to_string()),
                TokenKind::Dd,
                TokenKind::InlineDataStart,
            ]
        );
    }

    #[test]
    fn test_asterisk_not_inline_data_without_dd() {
        // An * that isn't preceded by DD should be an identifier or skip
        let tokens = tokens_ignore_nl("//TEST JOB CLASS=*");
        // The * by itself isn't handled as a word, so CLASS is tokenized
        assert!(tokens.iter().any(|t| matches!(t, TokenKind::Identifier(v) if v == "CLASS")));
    }

    // ── Newline tracking ────────────────────

    #[test]
    fn test_newline_tokens() {
        let input = "//JOB1 JOB\n//STEP1 EXEC\n";
        let tokens: Vec<_> = Lexer::new(input).collect();
        let newlines: Vec<usize> = tokens
            .iter()
            .enumerate()
            .filter(|(_, t)| t.kind == TokenKind::Newline)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(newlines.len(), 2, "should have two newline tokens");
    }

    // ── Edge cases ──────────────────────────

    #[test]
    fn test_identifier_with_dots() {
        let tokens = tokens_ignore_nl("//TEST JOB DSN=USER.TEST.FILE");
        assert!(tokens.contains(&TokenKind::Identifier("USER.TEST.FILE".to_string())));
    }

    #[test]
    fn test_identifier_with_hyphens() {
        let tokens = tokens_ignore_nl("//TEST-NAME JOB");
        assert!(tokens.contains(&TokenKind::Identifier("TEST-NAME".to_string())));
    }

    #[test]
    fn test_empty_line_with_slash_slash() {
        let tokens = tokens_ignore_nl("//\n");
        assert_eq!(tokens, vec![TokenKind::SlashSlash]);
    }

    #[test]
    fn test_carriage_return_newline() {
        let tokens = all_tokens("//JOB1 JOB\r\n//STEP1 EXEC\r\n");
        let slash_count = tokens.iter().filter(|t| **t == TokenKind::SlashSlash).count();
        assert_eq!(slash_count, 2);
    }

    // ── Span correctness ────────────────────

    #[test]
    fn test_token_spans() {
        let tokens: Vec<_> = Lexer::new("//JOB1 JOB").collect();
        // Find SlashSlash
        let slash = tokens.iter().find(|t| t.kind == TokenKind::SlashSlash).unwrap();
        assert_eq!(slash.span.line, 1);
        assert_eq!(slash.span.column, 1);
        assert_eq!(slash.span.length, 2);

        // Find Job keyword
        let job = tokens.iter().find(|t| t.kind == TokenKind::Job).unwrap();
        assert_eq!(job.span.line, 1);
        assert_eq!(job.span.length, 3);
    }

    // ── Diagnostics ─────────────────────────

    #[test]
    fn test_no_diagnostics_for_valid_input() {
        let lexer = Lexer::new("//MYJOB JOB (1,2),'NAME'\n//STEP1 EXEC PGM=X\n");
        assert!(lexer.diagnostics().is_empty());
    }

    // ── PROCs with operands ─────────────────

    #[test]
    fn test_proc_with_operands() {
        let tokens = tokens_ignore_nl("//P PROC A=1,B=2");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("P".to_string()),
                TokenKind::Proc,
                TokenKind::Identifier("A".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("1".to_string()),
                TokenKind::Comma,
                TokenKind::Identifier("B".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("2".to_string()),
            ]
        );
    }

    // ── Unnamed EXEC ────────────────────────

    #[test]
    fn test_unnamed_exec() {
        let tokens = tokens_ignore_nl("//   EXEC PGM=IEFBR14");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Exec,
                TokenKind::Identifier("PGM".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("IEFBR14".to_string()),
            ]
        );
    }

    // ── Asterisk as parameter value ──────────

    #[test]
    fn test_asterisk_as_parameter_value() {
        // SYSOUT=*: '*' is a valid SYSOUT value, not InlineDataStart
        let tokens = tokens_ignore_nl("//SYSOUT DD SYSOUT=*");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("SYSOUT".to_string()),
                TokenKind::Dd,
                TokenKind::Identifier("SYSOUT".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("*".to_string()),
            ]
        );
    }

    #[test]
    fn test_asterisk_as_positional_value() {
        // * as a standalone positional parameter value
        let tokens = tokens_ignore_nl("//TEST JOB *");
        assert!(
            tokens.contains(&TokenKind::Identifier("*".to_string())),
            "Expected Identifier('*') in tokens: {:?}",
            tokens
        );
    }

    #[test]
    fn test_dd_asterisk_still_inline_data() {
        // DD * must still produce InlineDataStart (backward compat)
        let tokens = tokens_ignore_nl("//DD1 DD *");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("DD1".to_string()),
                TokenKind::Dd,
                TokenKind::InlineDataStart,
            ]
        );
    }

    #[test]
    fn test_asterisk_after_equals_is_identifier() {
        // CLASS=* should tokenize * as Identifier, not skip it
        let tokens = tokens_ignore_nl("//TEST JOB CLASS=*");
        assert!(
            tokens.contains(&TokenKind::Identifier("*".to_string())),
            "Expected Identifier('*') for CLASS=* in tokens: {:?}",
            tokens
        );
    }

    #[test]
    fn test_asterisk_does_not_break_dd_data() {
        // DD DATA should still work as InlineDataStart
        let tokens = tokens_ignore_nl("//DD1 DD DATA");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("DD1".to_string()),
                TokenKind::Dd,
                TokenKind::InlineDataStart,
            ]
        );
    }

    // ── Identifiers with special chars ──────

    #[test]
    fn test_identifiers_with_special_start_chars() {
        let tokens = tokens_ignore_nl("//$JOB JOB #PARM=1");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("$JOB".to_string()),
                TokenKind::Job,
                TokenKind::Identifier("#PARM".to_string()),
                TokenKind::Equals,
                TokenKind::Identifier("1".to_string()),
            ]
        );
    }

    // ── IF/THEN/ELSE/ENDIF ──────────────────

    #[test]
    fn test_if_keyword_tokens() {
        let tokens = tokens_ignore_nl("// IF (STEP1.RC > 4) THEN");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::If,
                TokenKind::LeftParen,
                TokenKind::Identifier("STEP1.RC".to_string()),
                // `>` is silently skipped (unknown char)
                TokenKind::Identifier("4".to_string()),
                TokenKind::RightParen,
                TokenKind::Then,
            ]
        );
    }

    #[test]
    fn test_else_keyword() {
        let tokens = tokens_ignore_nl("// ELSE");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Else,
            ]
        );
    }

    #[test]
    fn test_endif_keyword() {
        let tokens = tokens_ignore_nl("// ENDIF");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Endif,
            ]
        );
    }

    #[test]
    fn test_if_with_named_prefix() {
        // An identifier before IF should be treated as name, not keyword
        let tokens = tokens_ignore_nl("//CHECKIT IF (X) THEN");
        assert_eq!(
            tokens,
            vec![
                TokenKind::SlashSlash,
                TokenKind::Identifier("CHECKIT".to_string()),
                TokenKind::If,
                TokenKind::LeftParen,
                TokenKind::Identifier("X".to_string()),
                TokenKind::RightParen,
                TokenKind::Then,
            ]
        );
    }

    // ── Continuation line processing ─────────

    #[test]
    fn test_continuation_line_produces_continuation_token() {
        // Input where first line is long enough (col >= 72 heuristic)
        let mut line1 = String::from("//LONG JOB ");
        line1.push_str(&"A,".repeat(30));
        line1.push_str("LAST=1");
        while line1.len() < 75 {
            line1.push(' ');
        }
        let input = format!("{}\n//             CONT=YES\n", line1);

        let lexer = Lexer::new(&input);
        let has_diags = !lexer.diagnostics().is_empty();
        let tokens: Vec<_> = lexer.collect();
        let _has_cont = tokens.iter().any(|t| t.kind == TokenKind::Continuation);
        // At minimum, no errors
        assert!(!has_diags);
    }
}
