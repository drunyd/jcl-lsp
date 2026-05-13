//! Semantic token highlighting for JCL.
//!
//! Implements `textDocument/semanticTokens/full` using the
//! LSP semantic tokens protocol (3.16+).
//!
//! ## How It Works
//!
//! The module walks the JCL AST to classify every semantic element
//! (keywords, names, parameters, comments, strings) and produces
//! delta-encoded LSP semantic tokens. A separate source scan detects
//! symbolic variables (`&VAR`, `&&VAR`) not captured in the AST.
//!
//! ## Column Position Resolution
//!
//! Column positions are computed from byte offsets using a line index,
//! rather than relying on `Span.column` which may be inconsistently
//! 1-based or 0-based depending on how the lexer creates the span.
//! This ensures accurate 0-based LSP positions regardless of the
//! underlying span representation.
//!
//! ## Design
//!
//! - **AST-driven**: Tokens come from parsed structure, not regex.
//! - **Deterministic**: Same input always produces same tokens.
//! - **Side-effect free**: Pure function of source text input.
//! - **Maintainable**: Each token kind has a single emission point.
//!
//! ## Semantic vs Regex Highlighting
//!
//! Regex-based highlighting matches patterns (e.g., `/\bJOB\b/`) and
//! cannot distinguish `//MYJOB JOB` from `//MYPROC JOB` — both match
//! the same pattern. Semantic highlighting uses the AST to know that
//! `JOB` is a keyword, `MYJOB` is a job name, and parameters like
//! `DSN=` are parameter keywords. This provides accurate coloring
//! that respects JCL grammar.
//!
//! ## Enterprise Extensibility
//!
//! The collector is designed for incremental enrichment:
//! - New token types can be added to `TokenKind` and the legend
//! - New statement visitors follow the existing `visit_*` pattern
//! - Parameter keyword sets can be extended without modifying core logic
//! - The delta encoder is type-generic and handles any token ordering

use jcl_common::Span;
use jcl_parser::ast::*;
use tower_lsp::lsp_types::{
    SemanticToken, SemanticTokens, SemanticTokensLegend, SemanticTokenType,
};

/// JCL semantic token kinds mapped to LSP token type legend indices.
///
/// The discriminant values MUST match the legend order returned by
/// [`legend()`] — the LSP protocol indexes into the legend by these values.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenKind {
    /// JCL keywords: JOB, EXEC, DD, PROC, PEND, SET
    Keyword = 0,
    /// Named operations: JOB names, STEP names
    Function = 1,
    /// Symbolic variables: &VAR, &&VAR
    Variable = 2,
    /// DD names
    Property = 3,
    /// Quoted string literals
    String = 4,
    /// //* comment lines
    Comment = 5,
    /// JCL parameters: PGM=, DSN=, DISP=, etc.
    Parameter = 6,
}

/// Returns the semantic tokens legend for JCL.
///
/// The legend defines the mapping from JCL token kind indices to
/// standard LSP semantic token types. The order of `token_types`
/// must match the `TokenKind` discriminant values.
pub fn legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: vec![
            SemanticTokenType::KEYWORD,
            SemanticTokenType::FUNCTION,
            SemanticTokenType::VARIABLE,
            SemanticTokenType::PROPERTY,
            SemanticTokenType::STRING,
            SemanticTokenType::COMMENT,
            SemanticTokenType::PARAMETER,
        ],
        token_modifiers: vec![],
    }
}

/// Generates LSP semantic tokens from JCL source text.
///
/// Returns `SemanticTokens` with delta-encoded token data.
/// On parse failure, returns empty tokens rather than failing.
pub fn generate_semantic_tokens(source: &str) -> SemanticTokens {
    let collector = TokenCollector::collect(source);
    collector.finish()
}

/// Internal token before delta encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RawToken {
    line: u32,
    column: u32,
    length: u32,
    kind: TokenKind,
}

impl RawToken {
    fn new(line: u32, column: u32, length: u32, kind: TokenKind) -> Self {
        Self {
            line,
            column,
            length,
            kind,
        }
    }
}

/// Pre-computes line start byte offsets from source text.
///
/// Used to resolve accurate 0-based column positions from byte offsets,
/// which is more reliable than relying on `Span.column` values that
/// may be inconsistently 1-based or 0-based across different token types.
struct SourceLineIndex {
    line_starts: Vec<u32>,
}

impl SourceLineIndex {
    fn new(source: &str) -> Self {
        let mut line_starts = vec![0u32];
        for (i, &b) in source.as_bytes().iter().enumerate() {
            if b == b'\n' {
                line_starts.push((i + 1) as u32);
            }
        }
        Self { line_starts }
    }

    /// Converts a span to 0-based (line, column) using byte offsets.
    fn resolve(&self, span: &Span) -> (u32, u32) {
        let line = span.line.saturating_sub(1);
        let line_start = self
            .line_starts
            .get(line as usize)
            .copied()
            .unwrap_or(0);
        let col = span.offset.saturating_sub(line_start);
        (line, col)
    }
}

/// Collects semantic tokens by walking the JCL AST and scanning source.
///
/// ## Collection Order
///
/// Tokens are collected in AST-walk order (statement by statement,
/// parameter by parameter), which naturally corresponds to source
/// order. A final sort guarantees ordering for delta encoding.
struct TokenCollector {
    tokens: Vec<RawToken>,
    excluded_ranges: Vec<(u32, u32)>,
    line_index: SourceLineIndex,
}

impl TokenCollector {
    fn new(source: &str) -> Self {
        Self {
            tokens: Vec::new(),
            excluded_ranges: Vec::new(),
            line_index: SourceLineIndex::new(source),
        }
    }

    /// Collects all semantic tokens from source text.
    fn collect(source: &str) -> Self {
        let mut collector = Self::new(source);

        let file = match jcl_parser::parse_jcl(source) {
            Ok(file) => file,
            Err(_) => JclFile {
                statements: Vec::new(),
                span: Span::point(0, 1, 1),
            },
        };

        for stmt in &file.statements {
            match stmt {
                Statement::Job(job) => collector.visit_job(job),
                Statement::Exec(exec) => collector.visit_exec(exec),
                Statement::Dd(dd) => collector.visit_dd(dd),
                Statement::Set(set) => collector.visit_set(set),
                Statement::Comment(comment) => collector.visit_comment(comment),
            }
        }

        collector.scan_symbolic_variables(source);
        collector
    }

    /// Converts collected tokens into LSP `SemanticTokens` with delta encoding.
    fn finish(mut self) -> SemanticTokens {
        self.tokens.sort_by_key(|t| (t.line, t.column));
        SemanticTokens {
            result_id: None,
            data: self.encode_delta(),
        }
    }

    /// Encodes collected tokens into LSP delta-encoded format.
    ///
    /// Delta encoding stores each token's position relative to the previous
    /// token, which reduces the data size for dense token sequences:
    ///
    /// - `delta_line`: lines from previous token (0 = same line)
    /// - `delta_start`: characters from previous token start (same line),
    ///   or absolute column (new line)
    /// - `length`: token length in characters
    /// - `token_type`: index into the legend
    /// - `token_modifiers_bitset`: bitmask of modifier indices (unused)
    ///
    /// This is called the "relative" format in the LSP specification.
    fn encode_delta(self) -> Vec<SemanticToken> {
        let mut result = Vec::with_capacity(self.tokens.len());
        let mut prev_line = 0u32;
        let mut prev_col = 0u32;

        for token in self.tokens {
            let delta_line = token.line.saturating_sub(prev_line);
            let delta_start = if delta_line == 0 {
                token.column.saturating_sub(prev_col)
            } else {
                token.column
            };

            result.push(SemanticToken {
                delta_line,
                delta_start,
                length: token.length,
                token_type: token.kind as u32,
                token_modifiers_bitset: 0,
            });

            prev_line = token.line;
            prev_col = token.column;
        }

        result
    }

    /// Emits a raw token at the given position (0-based line, 0-based column).
    fn emit(&mut self, line: u32, column: u32, length: u32, kind: TokenKind) {
        if length == 0 {
            return;
        }
        self.tokens.push(RawToken::new(line, column, length, kind));
    }

    /// Emits a token from a source span, resolving position via byte offset.
    ///
    /// Uses `SourceLineIndex` to compute 0-based (line, column) from the
    /// span's offset and line number, which handles the lexer's inconsistent
    /// column convention between token types.
    fn emit_span(&mut self, span: Span, kind: TokenKind) {
        if span.length == 0 {
            return;
        }
        let (line, col) = self.line_index.resolve(&span);
        self.tokens.push(RawToken::new(line, col, span.length, kind));
        if kind == TokenKind::String || kind == TokenKind::Comment {
            self.excluded_ranges
                .push((span.offset, span.offset + span.length));
        }
    }

    // ── Statement visitors ─────────────────────────────────

    fn visit_job(&mut self, stmt: &JobStatement) {
        if let Some(span) = stmt.name_span {
            self.emit_span(span, TokenKind::Function);
        }
        self.emit_span(stmt.keyword_span, TokenKind::Keyword);
        self.visit_params(&stmt.params);
    }

    fn visit_exec(&mut self, stmt: &ExecStatement) {
        if let Some(span) = stmt.name_span {
            self.emit_span(span, TokenKind::Function);
        }
        self.emit_span(stmt.keyword_span, TokenKind::Keyword);
        self.visit_params(&stmt.params);
    }

    fn visit_dd(&mut self, stmt: &DdStatement) {
        if let Some(span) = stmt.name_span {
            self.emit_span(span, TokenKind::Property);
        }
        self.emit_span(stmt.keyword_span, TokenKind::Keyword);
        if !stmt.inline_data {
            self.visit_params(&stmt.params);
        }
    }

    fn visit_set(&mut self, stmt: &SetStatement) {
        self.emit_span(stmt.keyword_span, TokenKind::Keyword);
        self.visit_params(&stmt.params);
    }

    fn visit_comment(&mut self, stmt: &CommentStatement) {
        self.emit_span(stmt.span, TokenKind::Comment);
    }

    // ── Parameter walking ──────────────────────────────────

    fn visit_params(&mut self, params: &[Parameter]) {
        for param in params {
            match param {
                Parameter::Keyword(kw) => self.visit_keyword_param(kw),
                Parameter::Positional(pos) => self.visit_value(&pos.value),
                Parameter::Group(sub_params, _) => self.visit_params(sub_params),
            }
        }
    }

    fn visit_keyword_param(&mut self, param: &KeywordParameter) {
        if param.keyword.is_empty() {
            return;
        }
        let (line, col) = self.line_index.resolve(&param.span);
        self.emit(line, col, param.keyword.len() as u32, TokenKind::Parameter);

        if let Some(ref value) = param.value {
            self.visit_value(value);
        }
    }

    fn visit_value(&mut self, value: &Value) {
        match value {
            Value::String(_, span) => {
                self.emit_span(*span, TokenKind::String);
            }
            Value::Identifier(_, _) => {}
            Value::Group(params, _) => {
                self.visit_params(params);
            }
        }
    }

    // ── Symbolic variable scanning ─────────────────────────

    /// Scans source for symbolic variables (`&NAME`, `&&NAME`).
    ///
    /// The JCL lexer does not capture `&`-prefixed identifiers as tokens,
    /// so symbolic variables are not represented in the AST. This method
    /// performs a linear scan of the source text to detect them.
    ///
    /// Positions inside comment tokens and string literal tokens are
    /// skipped to avoid overlapping tokens.
    fn scan_symbolic_variables(&mut self, source: &str) {
        let bytes = source.as_bytes();
        let len = bytes.len();
        let mut byte_pos = 0;
        let mut line: u32 = 0;
        let mut col: u32 = 0;

        while byte_pos < len {
            let c = bytes[byte_pos] as char;

            match c {
                '\n' => {
                    line += 1;
                    col = 0;
                    byte_pos += 1;
                    continue;
                }
                '\r' => {
                    byte_pos += 1;
                    continue;
                }
                '&' if !self.is_excluded(byte_pos as u32) => {
                    if let Some((var_len, advance)) =
                        self.read_variable(bytes, byte_pos)
                    {
                        self.emit(line, col, var_len, TokenKind::Variable);
                        byte_pos += advance;
                        col += advance as u32;
                        continue;
                    }
                }
                _ => {}
            }

            byte_pos += 1;
            col += 1;
        }
    }

    /// Attempts to read a symbolic variable starting at `&`.
    /// Returns `(length, advance)` if a variable is found.
    fn read_variable(&self, bytes: &[u8], pos: usize) -> Option<(u32, usize)> {
        let len = bytes.len();
        let mut end = pos + 1;

        // Handle && prefix (temporary/JES symbols)
        if end < len && bytes[end] as char == '&' {
            end += 1;
        }

        // Need at least one identifier character after &/&&
        if end >= len || !is_ident_start(bytes[end] as char) {
            return None;
        }

        while end < len && is_ident_continue(bytes[end] as char) {
            end += 1;
        }

        let length = (end - pos) as u32;
        if length < 2 {
            return None;
        }

        Some((length, end - pos))
    }

    /// Returns true if the byte position falls within an excluded range
    /// (string literal or comment).
    fn is_excluded(&self, byte_pos: u32) -> bool {
        self.excluded_ranges
            .iter()
            .any(|&(start, end)| byte_pos >= start && byte_pos < end)
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c.is_ascii_digit() || c == '_' || c == '$' || c == '#' || c == '@'
}

fn is_ident_continue(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || c == '_'
        || c == '$'
        || c == '#'
        || c == '@'
        || c == '.'
        || c == '-'
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decodes delta-encoded tokens back into absolute positions.
    fn decode_tokens(tokens: &[SemanticToken]) -> Vec<(u32, u32, u32, u32)> {
        let mut result = Vec::with_capacity(tokens.len());
        let mut line = 0u32;
        let mut col = 0u32;

        for token in tokens {
            line += token.delta_line;
            if token.delta_line == 0 {
                col += token.delta_start;
            } else {
                col = token.delta_start;
            }
            result.push((line, col, token.length, token.token_type));
        }

        result
    }

    fn tokens_for(source: &str) -> Vec<(u32, u32, u32, u32)> {
        let semantic = generate_semantic_tokens(source);
        decode_tokens(&semantic.data)
    }

    fn assert_token_at(
        tokens: &[(u32, u32, u32, u32)],
        index: usize,
        line: u32,
        column: u32,
        length: u32,
        kind: u32,
    ) {
        if index >= tokens.len() {
            panic!(
                "Token index {index} out of bounds (only {} tokens)",
                tokens.len()
            );
        }
        let (l, c, len, k) = tokens[index];
        assert_eq!(
            (l, c, len, k),
            (line, column, length, kind),
            "Token {index} mismatch"
        );
    }

    // ── Edge cases ─────────────────────────────────────────

    #[test]
    fn test_empty_input() {
        let tokens = tokens_for("");
        assert!(tokens.is_empty(), "Expected no tokens for empty input");
    }

    #[test]
    fn test_malformed_input() {
        let tokens = tokens_for("//MYJOB JOB 'unclosed\n");
        assert!(tokens.is_empty(), "Expected no tokens for malformed input");
    }

    #[test]
    fn test_non_jcl_input() {
        let tokens = tokens_for("some random text");
        assert!(tokens.is_empty(), "Expected no tokens for non-JCL text");
    }

    #[test]
    fn test_only_newlines() {
        let tokens = tokens_for("\n\n\n");
        assert!(tokens.is_empty());
    }

    // ── JOB statements ────────────────────────────────────

    #[test]
    fn test_job_statement() {
        let tokens = tokens_for("//MYJOB JOB");
        assert_eq!(tokens.len(), 2, "Expected 2 tokens for JOB statement");

        // Token 0: "MYJOB" → Function (kind 1)
        // "MYJOB" starts at byte offset 2: 0-based column 2
        assert_token_at(&tokens, 0, 0, 2, 5, 1);
        // Token 1: "JOB" → Keyword (kind 0)
        // "JOB" starts at byte offset 8 (after "//MYJOB "): 0-based column 8
        assert_token_at(&tokens, 1, 0, 8, 3, 0);
    }

    #[test]
    fn test_job_with_unnamed() {
        let tokens = tokens_for("// JOB");
        assert_eq!(tokens.len(), 1, "Expected 1 token for unnamed JOB");
        // "JOB" starts at byte offset 3: 0-based column 3
        assert_token_at(&tokens, 0, 0, 3, 3, 0);
    }

    #[test]
    fn test_job_with_params() {
        let tokens = tokens_for("//MYJOB JOB CLASS=A,MSGCLASS=X");
        assert_eq!(tokens.len(), 4, "Expected 4 tokens for JOB with params");
        assert_token_at(&tokens, 0, 0, 2, 5, 1);
        assert_token_at(&tokens, 1, 0, 8, 3, 0);
        assert_token_at(&tokens, 2, 0, 12, 5, 6);
        assert_token_at(&tokens, 3, 0, 20, 8, 6);
    }

    // ── EXEC statements ───────────────────────────────────

    #[test]
    fn test_exec_statement() {
        let tokens = tokens_for("//STEP1 EXEC PGM=IEFBR14");
        assert_eq!(tokens.len(), 3, "Expected 3 tokens for EXEC statement");
        assert_token_at(&tokens, 0, 0, 2, 5, 1);
        assert_token_at(&tokens, 1, 0, 8, 4, 0);
        // PGM starts at byte offset 13: col 13
        assert_token_at(&tokens, 2, 0, 13, 3, 6);
    }

    #[test]
    fn test_exec_unnamed() {
        let tokens = tokens_for("// EXEC PGM=IEFBR14");
        assert_eq!(tokens.len(), 2, "Expected 2 tokens for unnamed EXEC");
        assert_token_at(&tokens, 0, 0, 3, 4, 0);
        assert_token_at(&tokens, 1, 0, 8, 3, 6);
    }

    // ── DD statements ─────────────────────────────────────

    #[test]
    fn test_dd_statement() {
        let tokens = tokens_for("//DD1 DD DSN=TEST,DISP=SHR");
        assert_eq!(tokens.len(), 4, "Expected 4 tokens for DD statement");
        assert_token_at(&tokens, 0, 0, 2, 3, 3);
        assert_token_at(&tokens, 1, 0, 6, 2, 0);
        assert_token_at(&tokens, 2, 0, 9, 3, 6);
        assert_token_at(&tokens, 3, 0, 18, 4, 6);
    }

    #[test]
    fn test_dd_unnamed() {
        let tokens = tokens_for("// DD DUMMY");
        // DUMMY is a positional parameter (no = sign), so it's not
        // highlighted as a parameter token — only the DD keyword is.
        assert_eq!(tokens.len(), 1, "Expected 1 token for unnamed DD");
        assert_token_at(&tokens, 0, 0, 3, 2, 0);
    }

    // ── SET statements ────────────────────────────────────

    #[test]
    fn test_set_statement() {
        let tokens = tokens_for("// SET SYMDEL=YES");
        assert_eq!(tokens.len(), 2, "Expected 2 tokens for SET statement");
        assert_token_at(&tokens, 0, 0, 3, 3, 0);
        assert_token_at(&tokens, 1, 0, 7, 6, 6);
    }

    // ── Comments ──────────────────────────────────────────

    #[test]
    fn test_comment_line() {
        let tokens = tokens_for("//* THIS IS A COMMENT");
        assert_eq!(tokens.len(), 1, "Expected 1 token for comment");
        assert_token_at(&tokens, 0, 0, 0, 21, 5);
    }

    #[test]
    fn test_empty_comment() {
        let tokens = tokens_for("//*");
        assert_eq!(tokens.len(), 1);
        assert_token_at(&tokens, 0, 0, 0, 3, 5);
    }

    // ── String literals ───────────────────────────────────

    #[test]
    fn test_string_parameter() {
        let tokens = tokens_for("//MYJOB JOB 'My Job'");
        assert_eq!(tokens.len(), 3, "Expected 3 tokens for JOB with string");
        assert_token_at(&tokens, 0, 0, 2, 5, 1);
        assert_token_at(&tokens, 1, 0, 8, 3, 0);
        assert_token_at(&tokens, 2, 0, 12, 8, 4);
    }

    #[test]
    fn test_string_in_keyword_param() {
        let tokens = tokens_for("//STEP1 EXEC PGM=IEFBR14,PARM='value'");
        assert_eq!(tokens.len(), 5);
        assert_token_at(&tokens, 0, 0, 2, 5, 1);
        assert_token_at(&tokens, 1, 0, 8, 4, 0);
        assert_token_at(&tokens, 2, 0, 13, 3, 6);
        assert_token_at(&tokens, 3, 0, 25, 4, 6);
        let (_, _, len, kind) = tokens[4];
        assert_eq!(len, 7, "Expected 'value' string (with quotes) length 7");
        assert_eq!(kind, 4, "Expected String kind");
    }

    // ── PROCs and PENDs ───────────────────────────────────

    #[test]
    fn test_proc_statement() {
        let tokens = tokens_for("//MYPROC PROC");
        assert_eq!(tokens.len(), 2);
        assert_token_at(&tokens, 0, 0, 2, 6, 1);
        assert_token_at(&tokens, 1, 0, 9, 4, 0);
    }

    #[test]
    fn test_pend_statement() {
        let tokens = tokens_for("// PEND");
        assert_eq!(tokens.len(), 1);
        assert_token_at(&tokens, 0, 0, 3, 4, 0);
    }

    // ── Symbolic variables ────────────────────────────────

    #[test]
    fn test_symbolic_variable() {
        let tokens = tokens_for("// SET VAR=&SYSUID");
        assert_eq!(tokens.len(), 3);
        assert_token_at(&tokens, 0, 0, 3, 3, 0);
        assert_token_at(&tokens, 1, 0, 7, 3, 6);
        // &SYSUID at byte 11: col 11, length 7
        assert_token_at(&tokens, 2, 0, 11, 7, 2);
    }

    #[test]
    fn test_temporary_symbol() {
        let tokens = tokens_for("// SET VAR=&&TEMP");
        assert_eq!(tokens.len(), 3);
        // &&TEMP at byte 11: col 11, length 6
        assert_token_at(&tokens, 2, 0, 11, 6, 2);
    }

    #[test]
    fn test_variable_not_detected_in_comment() {
        let tokens = tokens_for("//* THIS IS &NOT_A_VAR");
        assert_eq!(tokens.len(), 1, "Only comment token expected");
        assert_token_at(&tokens, 0, 0, 0, 22, 5);
    }

    // ── Multiple statements ───────────────────────────────

    #[test]
    fn test_multiple_statements() {
        let source = "//JOB1 JOB\n//STEP1 EXEC PGM=X\n";
        let tokens = tokens_for(source);
        assert_eq!(tokens.len(), 5);

        // Line 0: "//JOB1 JOB"
        assert_token_at(&tokens, 0, 0, 2, 4, 1);  // JOB1
        assert_token_at(&tokens, 1, 0, 7, 3, 0);  // JOB
        // Line 1: "//STEP1 EXEC PGM=X"
        assert_token_at(&tokens, 2, 1, 2, 5, 1);  // STEP1
        assert_token_at(&tokens, 3, 1, 8, 4, 0);  // EXEC
        assert_token_at(&tokens, 4, 1, 13, 3, 6); // PGM
    }

    #[test]
    fn test_full_jcl() {
        let source = "//MYJOB JOB CLASS=A\n//STEP1 EXEC PGM=IEFBR14\n//DD1 DD DSN=TEST.DATA,DISP=SHR\n";
        let tokens = tokens_for(source);
        assert_eq!(tokens.len(), 10);

        // Line 0: "//MYJOB JOB CLASS=A"
        assert_token_at(&tokens, 0, 0, 2, 5, 1);
        assert_token_at(&tokens, 1, 0, 8, 3, 0);
        assert_token_at(&tokens, 2, 0, 12, 5, 6);

        // Line 1: "//STEP1 EXEC PGM=IEFBR14"
        assert_token_at(&tokens, 3, 1, 2, 5, 1);
        assert_token_at(&tokens, 4, 1, 8, 4, 0);
        assert_token_at(&tokens, 5, 1, 13, 3, 6);

        // Line 2: "//DD1 DD DSN=TEST.DATA,DISP=SHR"
        assert_token_at(&tokens, 6, 2, 2, 3, 3);
        assert_token_at(&tokens, 7, 2, 6, 2, 0);
        assert_token_at(&tokens, 8, 2, 9, 3, 6);
        assert_token_at(&tokens, 9, 2, 23, 4, 6);
    }

    // ── Delta encoding ────────────────────────────────────

    #[test]
    fn test_delta_encoding_ordering() {
        let tokens = generate_semantic_tokens("//MYJOB JOB\n//STEP1 EXEC");
        let data = tokens.data;
        let decoded = decode_tokens(&data);
        assert_eq!(decoded.len(), 4);

        assert_eq!(decoded[0], (0, 2, 5, 1));
        assert_eq!(decoded[1], (0, 8, 3, 0));
        assert_eq!(decoded[2], (1, 2, 5, 1));
        assert_eq!(decoded[3], (1, 8, 4, 0));
    }

    #[test]
    fn test_delta_encoding_same_line() {
        let tokens = generate_semantic_tokens("//DD1 DD DSN=X");
        let decoded = decode_tokens(&tokens.data);

        for &(line, _, _, _) in &decoded {
            assert_eq!(line, 0, "All tokens should be on line 0");
        }

        for i in 1..decoded.len() {
            assert!(
                decoded[i].1 > decoded[i - 1].1,
                "Tokens should be in increasing column order on same line"
            );
        }
    }

    #[test]
    fn test_delta_encoding_new_line_resets_column() {
        let tokens = generate_semantic_tokens("//A JOB\n//B EXEC");
        let decoded = decode_tokens(&tokens.data);

        assert_eq!(decoded.len(), 4);
        assert_eq!(decoded[0].0, 0);
        assert_eq!(decoded[2].0, 1);
        assert_eq!(decoded[2].1, 2);
    }

    // ── Legend consistency ────────────────────────────────

    #[test]
    fn test_legend_type_count() {
        let l = legend();
        assert_eq!(
            l.token_types.len(),
            7,
            "Legend should have 7 token types matching TokenKind variants"
        );
    }

    #[test]
    fn test_legend_no_modifiers() {
        let l = legend();
        assert!(l.token_modifiers.is_empty());
    }

    // ── Mixed scenarios ───────────────────────────────────

    #[test]
    fn test_jcl_with_comment_and_params() {
        let source = "//MYJOB JOB\n//* Comment\n//STEP1 EXEC PGM=X\n";
        let tokens = tokens_for(source);
        assert_eq!(tokens.len(), 6);

        let comment_token = tokens[2];
        assert_eq!(comment_token.0, 1, "Comment on line 1");
        assert_eq!(comment_token.3, 5, "Comment token type");
    }

    #[test]
    fn test_jcl_with_positional_param() {
        let tokens = tokens_for("//MYJOB JOB (ACCT,'Prog')");
        assert_eq!(tokens.len(), 3);
        // 'Prog' at byte offset: let's count
        // "//MYJOB JOB (ACCT,'Prog')"
        // Position 0-1: //
        // 2-6: MYJOB
        // 7: space
        // 8-10: JOB
        // 11: space
        // 12: (
        // 13-16: ACCT
        // 17: ,
        // 18: '
        // 19-22: Prog
        // 23: '
        // 24: )
        // 'Prog' starts at byte 18, length 6 (includes quotes)
        assert_token_at(&tokens, 2, 0, 18, 6, 4);
    }

    #[test]
    fn test_jcl_with_inline_data() {
        let tokens = tokens_for("//DD1 DD *\nsome data\n//DD2 DD DUMMY");
        // DD1 (Prop), DD (Key), DD2 (Prop), DD (Key)
        // DUMMY is positional (no = sign), not highlighted as parameter
        assert_eq!(tokens.len(), 4);
    }

    #[test]
    fn test_parameter_keyword_known_list() {
        let tokens = tokens_for("//MYJOB JOB MSGLEVEL=(1,1),CLASS=A,NOTIFY=&SYSUID");
        assert_eq!(tokens.len(), 6);
        assert_token_at(&tokens, 2, 0, 12, 8, 6);  // MSGLEVEL
        assert_token_at(&tokens, 3, 0, 27, 5, 6);  // CLASS
        assert_token_at(&tokens, 4, 0, 35, 6, 6);  // NOTIFY
        assert_token_at(&tokens, 5, 0, 42, 7, 2);  // &SYSUID
    }

    // ── Variable exclusion in strings ─────────────────────

    #[test]
    fn test_var_not_scanned_inside_string() {
        let tokens = tokens_for("//STEP1 EXEC PARM='&SYSUID'");
        let var_tokens: Vec<_> = tokens
            .iter()
            .filter(|&&(_, _, _, kind)| kind == 2)
            .collect();
        assert!(
            var_tokens.is_empty(),
            "No variable tokens should be inside a string"
        );
    }

    #[test]
    fn test_variable_outside_string() {
        let tokens = tokens_for("//STEP1 EXEC PGM=IEFBR14,COND=(0,NE)");
        assert_eq!(tokens.len(), 4);
    }

    // ── SourceLineIndex ───────────────────────────────────

    #[test]
    fn test_source_line_index_single_line() {
        let idx = SourceLineIndex::new("//MYJOB JOB");
        let span = Span::new(2, 1, 3, 5);
        let (line, col) = idx.resolve(&span);
        assert_eq!(line, 0);
        assert_eq!(col, 2);
    }

    #[test]
    fn test_source_line_index_multi_line() {
        let idx = SourceLineIndex::new("//JOB1 JOB\n//STEP1 EXEC");
        // STEP1 at byte offset 13 (12 after \n + 2 for //)
        // Actually: //JOB1 JOB = 10 bytes, \n = 1 byte, so line 2 starts at offset 11
        // "//STEP1" = 2 + 5 = 7 bytes, so STEP1 starts at byte offset 11 + 2 = 13
        let span = Span::new(13, 2, 3, 5);
        let (line, col) = idx.resolve(&span);
        assert_eq!(line, 1);
        assert_eq!(col, 2);
    }

    #[test]
    fn test_source_line_index_trailing_newline() {
        let idx = SourceLineIndex::new("//JOB1 JOB\n");
        let span = Span::new(0, 1, 1, 2);
        let (line, col) = idx.resolve(&span);
        assert_eq!(line, 0);
        assert_eq!(col, 0);
    }
}
