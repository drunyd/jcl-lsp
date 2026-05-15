//! Semantic token highlighting for JCL.
//!
//! Implements `textDocument/semanticTokens/full` using the
//! LSP semantic tokens protocol (3.16+).
//!
//! ## How It Works
//!
//! The module walks the JCL AST to classify every semantic element
//! and produces delta-encoded LSP semantic tokens.
//!
//! Classification derives exclusively from the AST and its structure:
//! statement type identifies the role of each name (job/step/DD),
//! parameter structure identifies properties vs values, and identifier
//! content identifies symbolic variable references (`&VAR`, `&&VAR`).
//!
//! ## Column Position Resolution
//!
//! Column positions are computed from byte offsets using a line index,
//! rather than relying on `Span.column` which may be inconsistently
//! 1-based or 0-based depending on how the lexer creates the span.
//! This ensures accurate 0-based LSP positions regardless of the
//! underlying span representation.
//!
//! ## Semantic Token Categories
//!
//! The following JCL semantic entities are classified:
//!
//! | JCL Concept          | LSP Token     | Why |
//! |----------------------|---------------|-----|
//! | JOB/EXEC/DD/PROC...  | keyword       | Core language syntax constructs |
//! | Job names            | namespace     | Top-level execution boundary |
//! | Step names           | function      | Executable workflow node |
//! | DD names             | variable      | Named runtime resource handle |
//! | Parameters (PGM=...) | property      | Statement configuration attributes |
//! | Symbolic variables   | parameter     | Configurable execution inputs |
//! | Program names        | function      | Callable execution target |
//! | Dataset literals     | string        | External resource literal |
//! | Comments (//*)       | comment       | Non-executable metadata |
//!
//! ## Semantic vs Syntax Highlighting
//!
//! Syntax highlighting (e.g., Vim regex) matches textual patterns:
//! `/\bJOB\b/` highlights "JOB" regardless of context. Semantic
//! highlighting understands structure: `//MYJOB JOB` classifies
//! "JOB" as keyword and "MYJOB" as namespace, while `//DD1 DD`
//! classifies "DD" as keyword and "DD1" as variable.
//!
//! Both are complementary. Syntax highlighting provides fast,
//! pattern-based coloring. Semantic highlighting provides accurate,
//! grammar-aware coloring that respects JCL semantics.
//!
//! ## Design
//!
//! - **AST-driven**: Tokens come from parsed structure, not regex.
//! - **Deterministic**: Same input always produces same tokens.
//! - **Side-effect free**: Pure function of source text input.
//! - **Maintainable**: Each semantic role has a single emission point.
//!
//! ## Enterprise Extensibility
//!
//! The collector is designed for incremental enrichment:
//! - New token types can be added to `TokenKind` and the legend.
//! - New statement visitors follow the existing `visit_*` pattern.
//! - The delta encoder is type-generic and handles any token ordering.

use jcl_common::Span;
use jcl_parser::ast::*;
use tower_lsp::lsp_types::{
    SemanticToken, SemanticTokens, SemanticTokensLegend, SemanticTokenType,
};

/// JCL semantic token kinds mapped to LSP token type legend indices.
///
/// The discriminant values MUST match the legend order returned by
/// [`legend()`] — the LSP protocol indexes into the legend by these values.
///
/// ## Classification Rationale
///
/// Each token kind maps to a JCL semantic entity with a specific operational
/// meaning, chosen to make the highlighting useful for enterprise JCL
/// reading and troubleshooting:
///
/// - **keyword**: Structural JCL keywords (JOB, EXEC, DD, PROC, PEND, SET).
///   These are the scaffolding of JCL — they tell you what each statement does.
///
/// - **namespace**: Job names. A job is the top-level execution boundary,
///   analogous to a namespace in programming languages — it contains and
///   scopes everything else.
///
/// - **function**: Step names (executable workflow nodes) and program names
///   (IEFBR14, IDCAMS — the actual programs being called). Both represent
///   execution — steps are the "what runs when", programs are the "what runs".
///
/// - **variable**: DD names. A DD name is a runtime resource handle that
///   programs use to reference datasets, devices, or inline data. They
///   behave like named variables/resources in programming.
///
/// - **property**: Parameters like PGM=, DSN=, DISP=, SPACE=, UNIT=.
///   These configure statement behavior — they are declarative metadata
///   attached to a statement, similar to configuration properties.
///
/// - **parameter**: Symbolic variables (`&ENV`, `&SYSUID`) and SET variable
///   names. Symbolics are substitution-time inputs that parameterize JCL
///   execution. They behave like function/macro parameters.
///
/// - **string**: Quoted dataset name literals (`'MY.DATA.SET'`). Dataset
///   names are opaque external resource identifiers — literals rather than
///   semantic references.
///
/// - **comment**: Non-executable metadata lines (`//*`).
///
/// These choices prioritize operational usefulness over theoretical purity.
/// JCL is an infrastructure control language, not a general-purpose
/// programming language, and the token mapping reflects how JCL
/// programmers think about these entities.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenKind {
    /// JCL keywords: JOB, EXEC, DD, PROC, PEND, SET
    Keyword = 0,
    /// Job names (e.g., `MYJOB` in `//MYJOB JOB`)
    Namespace = 1,
    /// Step names, program names (PGM=, PROC=), PROC names
    Function = 2,
    /// DD names (e.g., `SYSUT1` in `//SYSUT1 DD`)
    Variable = 3,
    /// JCL parameters: PGM=, DSN=, DISP=, SPACE=, UNIT=, etc.
    Property = 4,
    /// Symbolic variables (`&VAR`, `&&VAR`) and SET variable names
    Parameter = 5,
    /// Quoted string literals
    String = 6,
    /// //* comment lines
    Comment = 7,
}

/// Returns the semantic tokens legend for JCL.
///
/// The legend defines the mapping from JCL token kind indices to
/// standard LSP semantic token types. The order of `token_types`
/// must match the `TokenKind` discriminant values.
///
/// ## Legend Stability
///
/// The legend is defined once and remains stable across editor sessions.
/// Adding or reordering token types changes legend indices, which
/// invalidates cached semantic tokens in the editor. Changes to the
/// legend should be intentional and documented.
pub fn legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: vec![
            SemanticTokenType::KEYWORD,
            SemanticTokenType::NAMESPACE,
            SemanticTokenType::FUNCTION,
            SemanticTokenType::VARIABLE,
            SemanticTokenType::PROPERTY,
            SemanticTokenType::PARAMETER,
            SemanticTokenType::STRING,
            SemanticTokenType::COMMENT,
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

    /// Converts a raw byte offset to 0-based (line, column).
    ///
    /// Used to compute accurate positions for sub-spans within identifiers
    /// (e.g., `&ENV` within `PRE.&ENV.DATA`), where the sub-span begins
    /// at an offset that falls mid-line rather than at a span boundary.
    fn resolve_offset(&self, offset: u32) -> (u32, u32) {
        let line = match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[line];
        (line as u32, offset - line_start)
    }
}

/// Parameter visit context indicating the semantic role of
/// parameters within the current statement.
///
/// This affects how keywords and positional values are classified:
///
/// - `Normal`: Standard keyword params → `Property`, positional → plain value
/// - `Exec`: Positional identifiers → `Function` (procedure names)
/// - `Set`: Keyword params → `Parameter` (symbolic variable definitions)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ctx {
    Normal,
    Exec,
    Set,
}

/// Collects semantic tokens by walking the JCL AST.
///
/// ## Collection Order
///
/// Tokens are collected in AST-walk order (statement by statement,
/// parameter by parameter), which naturally corresponds to source
/// order. A final sort guarantees ordering for delta encoding.
///
/// ## Symbolic Variable Detection
///
/// Symbolic variables (`&VAR`, `&&VAR`) appear within identifier
/// tokens in the AST (JCL lexer does not split `&`-prefixed names
/// into separate tokens). Instead of scanning raw source text,
/// the collector inspects identifier *values* within the AST's
/// known parameter structure — detecting `&`-prefixed substrings
/// and computing their sub-spans within the parent identifier span.
///
/// This approach preserves pure AST-driven classification: every
/// token emitted corresponds to a node or sub-region of a node
/// discovered by walking the parse tree.
struct TokenCollector {
    tokens: Vec<RawToken>,
    line_index: SourceLineIndex,
}

impl TokenCollector {
    fn new(source: &str) -> Self {
        Self {
            tokens: Vec::new(),
            line_index: SourceLineIndex::new(source),
        }
    }

    /// Collects all semantic tokens from source text.
    fn collect(source: &str) -> Self {
        let mut collector = Self::new(source);

        let (file, _diags) = jcl_parser::parse_jcl(source);

        for stmt in &file.statements {
            match stmt {
                Statement::Job(job) => collector.visit_job(job),
                Statement::Exec(exec) => collector.visit_exec(exec),
                Statement::Dd(dd) => collector.visit_dd(dd),
                Statement::Set(set) => collector.visit_set(set),
                Statement::Comment(comment) => collector.visit_comment(comment),
                Statement::If(if_stmt) => collector.visit_if(if_stmt),
                Statement::Invalid(_) => {} // no tokens for invalid statements
            }
        }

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
    }

    // ── Statement visitors ─────────────────────────────────

    /// Visit a JOB statement.
    ///
    /// Emits:
    /// - Job name → `Namespace` (top-level execution boundary)
    /// - JOB keyword → `Keyword`
    /// - Parameters → Properties / strings / symbolic variables
    fn visit_job(&mut self, stmt: &JobStatement) {
        if let Some(span) = stmt.name_span {
            self.emit_span(span, TokenKind::Namespace);
        }
        self.emit_span(stmt.keyword_span, TokenKind::Keyword);
        self.visit_params(&stmt.params, Ctx::Normal);
    }

    /// Visit an EXEC statement.
    ///
    /// Emits:
    /// - Step name → `Function` (executable workflow node)
    /// - EXEC keyword → `Keyword`
    /// - Positional params → `Function` (procedure names in EXEC)
    /// - PGM=/PROC= values → `Function` (callable programs)
    /// - Other params → Properties / strings / symbolic variables
    fn visit_exec(&mut self, stmt: &ExecStatement) {
        if let Some(span) = stmt.name_span {
            self.emit_span(span, TokenKind::Function);
        }
        self.emit_span(stmt.keyword_span, TokenKind::Keyword);
        self.visit_params(&stmt.params, Ctx::Exec);
    }

    /// Visit a DD statement.
    ///
    /// Emits:
    /// - DD name → `Variable` (runtime resource handle)
    /// - DD keyword → `Keyword`
    /// - Parameters → Properties / strings / symbolic variables
    fn visit_dd(&mut self, stmt: &DdStatement) {
        if let Some(span) = stmt.name_span {
            self.emit_span(span, TokenKind::Variable);
        }
        self.emit_span(stmt.keyword_span, TokenKind::Keyword);
        if !stmt.inline_data {
            self.visit_params(&stmt.params, Ctx::Normal);
        }
    }

    /// Visit a SET statement.
    ///
    /// Emits:
    /// - SET keyword → `Keyword`
    /// - Variable names → `Parameter` (symbolic variable definitions)
    ///   Unlike standard keyword params (which are `Property`), SET
    ///   params define symbolic variables. The keyword portion is the
    ///   variable name being assigned, making it a `Parameter` — not
    ///   a statement configuration attribute.
    fn visit_set(&mut self, stmt: &SetStatement) {
        self.emit_span(stmt.keyword_span, TokenKind::Keyword);
        self.visit_params(&stmt.params, Ctx::Set);
    }

    /// Visit an IF/THEN/ELSE/ENDIF conditional control flow statement.
    ///
    /// Emits:
    /// - IF keyword → `Keyword`
    /// - THEN keyword → `Keyword` (on the IF line)
    /// - ELSE keyword → `Keyword` (if present)
    /// - ENDIF keyword → `Keyword`
    /// - Recursively visits THEN and ELSE body statements
    fn visit_if(&mut self, stmt: &IfStatement) {
        self.emit_span(stmt.keyword_span, TokenKind::Keyword);
        self.emit_span(stmt.then_span, TokenKind::Keyword);

        // Visit statements in the THEN body
        for s in &stmt.then_body {
            self.visit_statement(s);
        }

        // Visit statements in the ELSE body (if present)
        if let Some(else_span) = stmt.else_span {
            self.emit_span(else_span, TokenKind::Keyword);
        }
        if let Some(ref else_body) = stmt.else_body {
            for s in else_body {
                self.visit_statement(s);
            }
        }

        self.emit_span(stmt.endif_span, TokenKind::Keyword);
    }

    /// Dispatch to the appropriate visitor for a statement.
    /// Used for IF body recursion.
    fn visit_statement(&mut self, stmt: &Statement) {
        match stmt {
            Statement::Job(job) => self.visit_job(job),
            Statement::Exec(exec) => self.visit_exec(exec),
            Statement::Dd(dd) => self.visit_dd(dd),
            Statement::Set(set) => self.visit_set(set),
            Statement::Comment(comment) => self.visit_comment(comment),
            Statement::If(if_stmt) => self.visit_if(if_stmt),
            Statement::Invalid(_) => {} // no tokens for invalid statements
        }
    }

    /// Visit a comment statement.
    ///
    /// Emits the entire comment line (including `//*` prefix) as `Comment`.
    fn visit_comment(&mut self, stmt: &CommentStatement) {
        self.emit_span(stmt.span, TokenKind::Comment);
    }

    // ── Parameter walking ──────────────────────────────────

    /// Walk a list of parameters with the given context.
    ///
    /// The context (`Ctx`) controls how keyword names and positional
    /// values are classified — see `Ctx` documentation for details.
    fn visit_params(&mut self, params: &[Parameter], ctx: Ctx) {
        for param in params {
            match param {
                Parameter::Keyword(kw) => self.visit_keyword_param(kw, ctx),
                Parameter::Positional(pos) => {
                    if ctx == Ctx::Exec {
                        // In EXEC, positional params are procedure names
                        if let Value::Identifier(_, span) = &pos.value {
                            self.emit_span(*span, TokenKind::Function);
                            continue;
                        }
                    }
                    self.visit_value(&pos.value);
                }
                Parameter::Group(sub_params, _) => self.visit_params(sub_params, ctx),
            }
        }
    }

    /// Visit a keyword parameter (e.g., `PGM=IEFBR14`, `DSN='MY.DATA.SET'`).
    ///
    /// Behavior depends on context:
    ///
    /// - In `Ctx::Set`: the keyword portion is a **symbolic variable name**
    ///   being defined → `Parameter`. The value is visited normally.
    /// - In `Ctx::Normal` | `Ctx::Exec`:
    ///   - The keyword portion is a **property name** → `Property`.
    ///   - If keyword is `PGM` or `PROC`, the value (if identifier) is a
    ///     **program/procedure name** → `Function`. This captures the
    ///     operational meaning: PGM=/PROC= reference callable execution
    ///     targets, not just property values.
    fn visit_keyword_param(&mut self, param: &KeywordParameter, ctx: Ctx) {
        if param.keyword.is_empty() {
            return;
        }
        let (line, col) = self.line_index.resolve(&param.span);
        let kw_kind = match ctx {
            Ctx::Set => TokenKind::Parameter,
            _ => TokenKind::Property,
        };
        self.emit(line, col, param.keyword.len() as u32, kw_kind);

        if let Some(ref value) = param.value {
            match (ctx, value) {
                (Ctx::Normal | Ctx::Exec, Value::Identifier(text, id_span))
                    if param.keyword == "PGM" || param.keyword == "PROC" =>
                {
                    // Program/procedure name reference in PGM= or PROC=
                    self.emit_span(*id_span, TokenKind::Function);
                }
                _ => self.visit_value(value),
            }
        }
    }

    /// Visit a parameter value (the right-hand side of a keyword=value
    /// pair, or a positional parameter).
    ///
    /// - `String` values → `String` (dataset name literals, etc.)
    /// - `Identifier` values → scanned for `&`-prefixed symbolic variables.
    ///   Identifiers without `&` produce no tokens (bare identifiers like
    ///   dataset member names or simple values are left unhighlighted).
    /// - `Group` values → recurse (e.g., `DISP=(NEW,KEEP)`).
    fn visit_value(&mut self, value: &Value) {
        match value {
            Value::String(_, span) => {
                self.emit_span(*span, TokenKind::String);
            }
            Value::Identifier(text, span) => {
                self.visit_identifier(text, *span);
            }
            Value::Group(params, _) => {
                self.visit_params(params, Ctx::Normal);
            }
        }
    }

    /// Scans an identifier value for `&`-prefixed symbolic variables
    /// and emits `Parameter` tokens for each found.
    ///
    /// ## Why AST-based rather than source-scan
    ///
    /// The JCL lexer now tokenizes `&NAME` and `&&NAME` as a single
    /// `Identifier` token, so the AST contains the full text including
    /// the `&` prefix. This method inspects identifier values within
    /// the AST and emits sub-span tokens for each `&`-prefixed symbolic
    /// variable found.
    ///
    /// We use a restricted character set (`is_symvar_continue`) that
    /// excludes `.` and `-` (which are part of `is_ident_continue`) so
    /// that only the variable name portion is highlighted — not the
    /// literal suffix (e.g., `&ENV` in `&ENV.DATA`, not `&ENV.DATA`).
    /// Scans an identifier value for `&`-prefixed symbolic variables
    /// and emits `Parameter` tokens for each found.
    ///
    /// ## Why AST-based rather than source-scan
    ///
    /// The JCL lexer now tokenizes `&NAME` and `&&NAME` as a single
    /// `Identifier` token, so the AST contains the full text including
    /// the `&` prefix. This method inspects identifier values within
    /// the AST and emits sub-span tokens for each `&`-prefixed symbolic
    /// variable found.
    ///
    /// We use a restricted character set (`is_symvar_continue`) that
    /// excludes `.` and `-` (which are part of `is_ident_continue`) so
    /// that only the variable name portion is highlighted — not the
    /// literal suffix (e.g., `&ENV` in `&ENV.DATA`, not `&ENV.DATA`).
    fn visit_identifier(&mut self, text: &str, span: Span) {
        if !text.contains('&') {
            return;
        }
        let bytes = text.as_bytes();
        let len = bytes.len();
        let mut i = 0;
        while i < len {
            if bytes[i] == b'&' {
                let var_start = i;
                i += 1;
                if i < len && bytes[i] == b'&' {
                    i += 1;
                }
                if i < len && is_ident_start(bytes[i] as char) {
                    i += 1;
                    while i < len && is_symvar_continue(bytes[i] as char) {
                        i += 1;
                    }
                    let var_len = (i - var_start) as u32;
                    if var_len >= 2 {
                        let sub_offset = span.offset + var_start as u32;
                        let (line, col) = self.line_index.resolve_offset(sub_offset);
                        self.emit(line, col, var_len, TokenKind::Parameter);
                    }
                }
            } else {
                i += 1;
            }
        }
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c.is_ascii_digit() || c == '_' || c == '$' || c == '#' || c == '@'
}

/// Character set for symbolic variable names (excludes `.` and `-`).
///
/// Unlike `is_ident_continue` which includes `.` and `-` for JCL identifiers
/// like dataset names, symbolic variable names contain only alphanumeric
/// characters and `_$#@`. The `.` suffix after a symbolic (e.g., `&ENV.DATA`)
/// is a literal dot appended during substitution — not part of the variable
/// name itself.
fn is_symvar_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '#' || c == '@'
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Standard token kind values for test assertions.
    /// Named constants make test expectations self-documenting.
    const K: u32 = TokenKind::Keyword as u32;    // 0
    const NS: u32 = TokenKind::Namespace as u32; // 1
    const FN: u32 = TokenKind::Function as u32;  // 2
    const V: u32 = TokenKind::Variable as u32;   // 3
    const PR: u32 = TokenKind::Property as u32;  // 4
    const PA: u32 = TokenKind::Parameter as u32; // 5
    const S: u32 = TokenKind::String as u32;     // 6
    const C: u32 = TokenKind::Comment as u32;    // 7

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
        // Malformed input still produces tokens for the valid prefix
        let tokens = tokens_for("//MYJOB JOB 'unclosed\n");
        assert!(!tokens.is_empty(), "Expected some tokens from valid prefix of malformed input");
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

        // Token 0: "MYJOB" → Namespace (kind NS=1)
        assert_token_at(&tokens, 0, 0, 2, 5, NS);
        // Token 1: "JOB" → Keyword (kind K=0)
        assert_token_at(&tokens, 1, 0, 8, 3, K);
    }

    #[test]
    fn test_job_with_unnamed() {
        let tokens = tokens_for("// JOB");
        assert_eq!(tokens.len(), 1, "Expected 1 token for unnamed JOB");
        assert_token_at(&tokens, 0, 0, 3, 3, K);
    }

    #[test]
    fn test_job_with_params() {
        let tokens = tokens_for("//MYJOB JOB CLASS=A,MSGCLASS=X");
        assert_eq!(tokens.len(), 4, "Expected 4 tokens for JOB with params");
        assert_token_at(&tokens, 0, 0, 2, 5, NS);
        assert_token_at(&tokens, 1, 0, 8, 3, K);
        assert_token_at(&tokens, 2, 0, 12, 5, PR);
        assert_token_at(&tokens, 3, 0, 20, 8, PR);
    }

    // ── EXEC statements ───────────────────────────────────

    #[test]
    fn test_exec_statement() {
        let tokens = tokens_for("//STEP1 EXEC PGM=IEFBR14");
        assert_eq!(tokens.len(), 4, "Expected 4 tokens for EXEC statement");
        // STEP1 → Function (kind FN=2)
        assert_token_at(&tokens, 0, 0, 2, 5, FN);
        // EXEC → Keyword (kind K=0)
        assert_token_at(&tokens, 1, 0, 8, 4, K);
        // PGM → Property (kind PR=4)
        assert_token_at(&tokens, 2, 0, 13, 3, PR);
        // IEFBR14 → Function (kind FN=2)
        assert_token_at(&tokens, 3, 0, 17, 7, FN);
    }

    #[test]
    fn test_exec_unnamed() {
        let tokens = tokens_for("// EXEC PGM=IEFBR14");
        assert_eq!(tokens.len(), 3, "Expected 3 tokens for unnamed EXEC");
        assert_token_at(&tokens, 0, 0, 3, 4, K);
        assert_token_at(&tokens, 1, 0, 8, 3, PR);
        assert_token_at(&tokens, 2, 0, 12, 7, FN);
    }

    #[test]
    fn test_exec_with_proc_keyword() {
        let tokens = tokens_for("//STEP1 EXEC PROC=MYPROC");
        assert_eq!(tokens.len(), 4);
        assert_token_at(&tokens, 0, 0, 2, 5, FN);
        assert_token_at(&tokens, 1, 0, 8, 4, K);
        assert_token_at(&tokens, 2, 0, 13, 4, PR);
        // MYPROC value in PROC= → Function
        assert_token_at(&tokens, 3, 0, 18, 6, FN);
    }

    #[test]
    fn test_exec_positional_proc_name() {
        let tokens = tokens_for("//STEP1 EXEC MYPROC");
        assert_eq!(tokens.len(), 3);
        assert_token_at(&tokens, 0, 0, 2, 5, FN);
        assert_token_at(&tokens, 1, 0, 8, 4, K);
        // Positional proc name → Function
        assert_token_at(&tokens, 2, 0, 13, 6, FN);
    }

    #[test]
    fn test_exec_with_multiple_params() {
        let tokens = tokens_for("//STEP1 EXEC PGM=IEFBR14,COND=(0,NE),REGION=4M");
        assert_eq!(tokens.len(), 6);
        assert_token_at(&tokens, 0, 0, 2, 5, FN);
        assert_token_at(&tokens, 1, 0, 8, 4, K);
        assert_token_at(&tokens, 2, 0, 13, 3, PR);
        assert_token_at(&tokens, 3, 0, 17, 7, FN);
        assert_token_at(&tokens, 4, 0, 25, 4, PR);
        assert_token_at(&tokens, 5, 0, 37, 6, PR);
    }

    // ── DD statements ─────────────────────────────────────

    #[test]
    fn test_dd_statement() {
        let tokens = tokens_for("//DD1 DD DSN=TEST,DISP=SHR");
        assert_eq!(tokens.len(), 4, "Expected 4 tokens for DD statement");
        // DD1 → Variable (kind V=3)
        assert_token_at(&tokens, 0, 0, 2, 3, V);
        // DD → Keyword (kind K=0)
        assert_token_at(&tokens, 1, 0, 6, 2, K);
        // DSN → Property (kind PR=4)
        assert_token_at(&tokens, 2, 0, 9, 3, PR);
        // DISP → Property (kind PR=4)
        assert_token_at(&tokens, 3, 0, 18, 4, PR);
    }

    #[test]
    fn test_dd_unnamed() {
        let tokens = tokens_for("// DD DUMMY");
        assert_eq!(tokens.len(), 1, "Expected 1 token for unnamed DD");
        assert_token_at(&tokens, 0, 0, 3, 2, K);
    }

    #[test]
    fn test_dd_with_string_value() {
        let tokens = tokens_for("//DD1 DD DSN='MY.DATA.SET'");
        assert_eq!(tokens.len(), 4);
        assert_token_at(&tokens, 0, 0, 2, 3, V);
        assert_token_at(&tokens, 1, 0, 6, 2, K);
        assert_token_at(&tokens, 2, 0, 9, 3, PR);
        // 'MY.DATA.SET' is a string — emitted by visit_value
        let stokens: Vec<_> = tokens.iter().filter(|&&(_, _, _, k)| k == S).collect();
        assert_eq!(stokens.len(), 1, "Expected 1 string token");
        let slen = stokens[0].2;
        assert_eq!(slen, 13u32, "Expected 'MY.DATA.SET' length 13 (incl. quotes)");
    }

    // ── SET statements ────────────────────────────────────

    #[test]
    fn test_set_statement() {
        let tokens = tokens_for("// SET SYMDEL=YES");
        assert_eq!(tokens.len(), 2, "Expected 2 tokens for SET statement");
        assert_token_at(&tokens, 0, 0, 3, 3, K);
        // SYMDEL is a SET variable name → Parameter (kind PA=5)
        assert_token_at(&tokens, 1, 0, 7, 6, PA);
    }

    #[test]
    fn test_set_multiple_vars() {
        //          1111111111222222
        // 0123456789012345678901234
        // // SET ENV=PROD,SYS=TEST
        // ENV at col 7, SYS at col 16
        let tokens = tokens_for("// SET ENV=PROD,SYS=TEST");
        assert_eq!(tokens.len(), 3);
        assert_token_at(&tokens, 0, 0, 3, 3, K);
        assert_token_at(&tokens, 1, 0, 7, 3, PA);
        assert_token_at(&tokens, 2, 0, 16, 3, PA);
    }

    // ── Comments ──────────────────────────────────────────

    #[test]
    fn test_comment_line() {
        let tokens = tokens_for("//* THIS IS A COMMENT");
        assert_eq!(tokens.len(), 1, "Expected 1 token for comment");
        assert_token_at(&tokens, 0, 0, 0, 21, C);
    }

    #[test]
    fn test_empty_comment() {
        let tokens = tokens_for("//*");
        assert_eq!(tokens.len(), 1);
        assert_token_at(&tokens, 0, 0, 0, 3, C);
    }

    // ── String literals ───────────────────────────────────

    #[test]
    fn test_string_parameter() {
        let tokens = tokens_for("//MYJOB JOB 'My Job'");
        assert_eq!(tokens.len(), 3, "Expected 3 tokens for JOB with string");
        assert_token_at(&tokens, 0, 0, 2, 5, NS);
        assert_token_at(&tokens, 1, 0, 8, 3, K);
        assert_token_at(&tokens, 2, 0, 12, 8, S);
    }

    #[test]
    fn test_string_in_keyword_param() {
        let tokens = tokens_for("//STEP1 EXEC PGM=IEFBR14,PARM='value'");
        assert_eq!(tokens.len(), 6);
        assert_token_at(&tokens, 0, 0, 2, 5, FN);
        assert_token_at(&tokens, 1, 0, 8, 4, K);
        assert_token_at(&tokens, 2, 0, 13, 3, PR);
        assert_token_at(&tokens, 3, 0, 17, 7, FN);
        // PARM → Property (kind PR=4)
        assert_token_at(&tokens, 4, 0, 25, 4, PR);
        // 'value' → String (kind S=6)
        let (_, _, slen, skind) = tokens[5];
        assert_eq!(slen, 7, "Expected 'value' string (with quotes) length 7");
        assert_eq!(skind, S, "Expected String kind");
    }

    // ── PROCs and PENDs ───────────────────────────────────

    #[test]
    fn test_proc_statement() {
        let tokens = tokens_for("//MYPROC PROC");
        assert_eq!(tokens.len(), 2);
        // MYPROC → Namespace (kind NS=1) — PROC name is top-level
        assert_token_at(&tokens, 0, 0, 2, 6, NS);
        assert_token_at(&tokens, 1, 0, 9, 4, K);
    }

    #[test]
    fn test_pend_statement() {
        let tokens = tokens_for("// PEND");
        assert_eq!(tokens.len(), 1);
        assert_token_at(&tokens, 0, 0, 3, 4, K);
    }

    // ── Symbolic variables ────────────────────────────────

    #[test]
    fn test_symbolic_variable() {
        let tokens = tokens_for("// SET VAR=&SYSUID");
        assert_eq!(tokens.len(), 3);
        assert_token_at(&tokens, 0, 0, 3, 3, K);
        // VAR → Parameter (SET variable name)
        assert_token_at(&tokens, 1, 0, 7, 3, PA);
        // &SYSUID → Parameter (symbolic variable reference)
        assert_token_at(&tokens, 2, 0, 11, 7, PA);
    }

    #[test]
    fn test_temporary_symbol() {
        let tokens = tokens_for("// SET VAR=&&TEMP");
        assert_eq!(tokens.len(), 3);
        assert_token_at(&tokens, 2, 0, 11, 6, PA);
    }

    #[test]
    fn test_symbolic_in_dd_param() {
        let tokens = tokens_for("//DD1 DD DSN=&ENV..DATA");
        // DD1 → Variable, DD → Keyword, DSN → Property, &ENV → Parameter
        assert_eq!(tokens.len(), 4);
        assert_token_at(&tokens, 0, 0, 2, 3, V);
        assert_token_at(&tokens, 1, 0, 6, 2, K);
        assert_token_at(&tokens, 2, 0, 9, 3, PR);
        assert_token_at(&tokens, 3, 0, 13, 4, PA);
    }

    #[test]
    fn test_variable_not_detected_in_comment() {
        let tokens = tokens_for("//* THIS IS &NOT_A_VAR");
        assert_eq!(tokens.len(), 1, "Only comment token expected");
        assert_token_at(&tokens, 0, 0, 0, 22, C);
    }

    #[test]
    fn test_var_not_scanned_inside_string() {
        let tokens = tokens_for("//STEP1 EXEC PARM='&SYSUID'");
        let var_tokens: Vec<_> = tokens
            .iter()
            .filter(|&&(_, _, _, kind)| kind == PA)
            .collect();
        assert!(
            var_tokens.is_empty(),
            "No parameter tokens should be inside a string"
        );
    }

    // ── Dataset literals ──────────────────────────────────

    #[test]
    fn test_dataset_literal_in_dsn() {
        let tokens = tokens_for("//DD1 DD DSN='MY.DATA.SET'");
        let string_tokens: Vec<_> = tokens.iter().filter(|&&(_, _, _, k)| k == S).collect();
        assert_eq!(string_tokens.len(), 1);
        let slen = string_tokens[0].2;
        assert_eq!(slen, 13u32); // 'MY.DATA.SET'
    }

    #[test]
    fn test_dataset_literal_in_dsn_with_symbolic_in_ident() {
        // DSN=&ENV: &ENV is now an identifier including the & prefix
        let tokens = tokens_for("//DD1 DD DSN=&ENV");
        assert_eq!(tokens.len(), 4);
        assert_token_at(&tokens, 2, 0, 9, 3, PR);
        // &ENV at offset 13, length 4, Parameter
        assert_token_at(&tokens, 3, 0, 13, 4, PA);
    }

    // ── Multiple statements ───────────────────────────────

    #[test]
    fn test_multiple_statements() {
        let source = "//JOB1 JOB\n//STEP1 EXEC PGM=X\n";
        let tokens = tokens_for(source);
        assert_eq!(tokens.len(), 6);

        // Line 0: "//JOB1 JOB"
        assert_token_at(&tokens, 0, 0, 2, 4, NS);
        assert_token_at(&tokens, 1, 0, 7, 3, K);
        // Line 1: "//STEP1 EXEC PGM=X"
        assert_token_at(&tokens, 2, 1, 2, 5, FN);
        assert_token_at(&tokens, 3, 1, 8, 4, K);
        assert_token_at(&tokens, 4, 1, 13, 3, PR);
        // X is a program name (PGM= value) → Function
        assert_token_at(&tokens, 5, 1, 17, 1, FN);
    }

    #[test]
    fn test_full_jcl() {
        let source = "//MYJOB JOB CLASS=A\n//STEP1 EXEC PGM=IEFBR14\n//DD1 DD DSN=TEST.DATA,DISP=SHR\n";
        let tokens = tokens_for(source);
        assert_eq!(tokens.len(), 11);

        // Line 0: "//MYJOB JOB CLASS=A"
        assert_token_at(&tokens, 0, 0, 2, 5, NS);
        assert_token_at(&tokens, 1, 0, 8, 3, K);
        assert_token_at(&tokens, 2, 0, 12, 5, PR);

        // Line 1: "//STEP1 EXEC PGM=IEFBR14"
        assert_token_at(&tokens, 3, 1, 2, 5, FN);
        assert_token_at(&tokens, 4, 1, 8, 4, K);
        assert_token_at(&tokens, 5, 1, 13, 3, PR);
        assert_token_at(&tokens, 6, 1, 17, 7, FN);

        // Line 2: "//DD1 DD DSN=TEST.DATA,DISP=SHR"
        assert_token_at(&tokens, 7, 2, 2, 3, V);
        assert_token_at(&tokens, 8, 2, 6, 2, K);
        assert_token_at(&tokens, 9, 2, 9, 3, PR);
        assert_token_at(&tokens, 10, 2, 23, 4, PR);
    }

    // ── Mixed semantic scenarios ──────────────────────────

    #[test]
    fn test_mixed_semantic_scenario() {
        // Full example from SEMANTIC_MODEL.md expected outcome
        let source = "//PAYROLL JOB CLASS=A\n//STEP01 EXEC PGM=IEFBR14\n//SYSUT1 DD DSN='MY.DATA.SET'\n";
        let tokens = tokens_for(source);
        // Expected: PAYROLL(NS) JOB(K) CLASS(PR) | STEP01(FN) EXEC(K) PGM(PR) IEFBR14(FN) | SYSUT1(V) DD(K) DSN(PR) 'MY.DATA.SET'(S)

        // PAYROLL → namespace
        assert_token_at(&tokens, 0, 0, 2, 7, NS);
        // JOB → keyword
        assert_token_at(&tokens, 1, 0, 10, 3, K);
        // CLASS → property
        assert_token_at(&tokens, 2, 0, 14, 5, PR);

        // STEP01 → function
        assert_token_at(&tokens, 3, 1, 2, 6, FN);
        // EXEC → keyword
        assert_token_at(&tokens, 4, 1, 9, 4, K);
        // PGM → property
        assert_token_at(&tokens, 5, 1, 14, 3, PR);
        // IEFBR14 → function (program name)
        assert_token_at(&tokens, 6, 1, 18, 7, FN);

        // SYSUT1 → variable
        assert_token_at(&tokens, 7, 2, 2, 6, V);
        // DD → keyword
        assert_token_at(&tokens, 8, 2, 9, 2, K);
        // DSN → property
        assert_token_at(&tokens, 9, 2, 12, 3, PR);
        // 'MY.DATA.SET' → string
        assert_token_at(&tokens, 10, 2, 16, 13, S);
    }

    #[test]
    fn test_proc_with_params() {
        let tokens = tokens_for("//MYPROC PROC CLASS=A");
        assert_eq!(tokens.len(), 3);
        assert_token_at(&tokens, 0, 0, 2, 6, NS);
        assert_token_at(&tokens, 1, 0, 9, 4, K);
        assert_token_at(&tokens, 2, 0, 14, 5, PR);
    }

    #[test]
    fn test_dd_with_symbolic_in_ident() {
        //          1111111111222222222
        // 0123456789012345678901234567
        // //DD1 DD DSN=TEST.&ENV.DATA
        // &ENV starts at offset 18
        let tokens = tokens_for("//DD1 DD DSN=TEST.&ENV.DATA");
        assert_eq!(tokens.len(), 4);
        assert_token_at(&tokens, 0, 0, 2, 3, V);
        assert_token_at(&tokens, 1, 0, 6, 2, K);
        assert_token_at(&tokens, 2, 0, 9, 3, PR);
        assert_token_at(&tokens, 3, 0, 18, 4, PA);
    }

    // ── Delta encoding ────────────────────────────────────

    #[test]
    fn test_delta_encoding_ordering() {
        let tokens = generate_semantic_tokens("//MYJOB JOB\n//STEP1 EXEC");
        let data = tokens.data;
        let decoded = decode_tokens(&data);
        assert_eq!(decoded.len(), 4);

        assert_eq!(decoded[0], (0, 2, 5, NS));
        assert_eq!(decoded[1], (0, 8, 3, K));
        assert_eq!(decoded[2], (1, 2, 5, FN));
        assert_eq!(decoded[3], (1, 8, 4, K));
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
            8,
            "Legend should have 8 token types matching TokenKind variants"
        );
    }

    #[test]
    fn test_legend_no_modifiers() {
        let l = legend();
        assert!(l.token_modifiers.is_empty());
    }

    #[test]
    fn test_legend_types_in_order() {
        let l = legend();
        assert_eq!(l.token_types[0], SemanticTokenType::KEYWORD);
        assert_eq!(l.token_types[1], SemanticTokenType::NAMESPACE);
        assert_eq!(l.token_types[2], SemanticTokenType::FUNCTION);
        assert_eq!(l.token_types[3], SemanticTokenType::VARIABLE);
        assert_eq!(l.token_types[4], SemanticTokenType::PROPERTY);
        assert_eq!(l.token_types[5], SemanticTokenType::PARAMETER);
        assert_eq!(l.token_types[6], SemanticTokenType::STRING);
        assert_eq!(l.token_types[7], SemanticTokenType::COMMENT);
    }

    // ── IF/THEN/ELSE/ENDIF ────────────────────────────────

    #[test]
    fn test_if_then_endif_keywords() {
        let tokens = tokens_for("// IF (COND) THEN\n//STEP1 EXEC PGM=X\n// ENDIF\n");
        // IF → Keyword, THEN → Keyword, ENDIF → Keyword
        let kw_count = tokens.iter().filter(|&&(_, _, _, k)| k == K).count();
        // At minimum: IF, THEN, ENDIF, EXEC (4 keywords)
        assert!(kw_count >= 4, "Expected at least 4 keywords, got {}", kw_count);
    }

    #[test]
    fn test_if_else_endif_keywords() {
        let tokens = tokens_for("// IF (COND) THEN\n//STEP1 EXEC PGM=X\n// ELSE\n//STEP2 EXEC PGM=Y\n// ENDIF\n");
        let kw_tokens: Vec<_> = tokens.iter().filter(|&&(_, _, _, k)| k == K).collect();
        // Should have: IF, THEN, ELSE, ENDIF, EXEC, EXEC
        assert_eq!(kw_tokens.len(), 6, "Expected 6 keywords");
    }

    #[test]
    fn test_if_body_statement_tokens() {
        let tokens = tokens_for("// IF (COND) THEN\n//STEP1 EXEC PGM=IEFBR14\n// ENDIF\n");
        let fn_tokens: Vec<_> = tokens.iter().filter(|&&(_, _, _, k)| k == FN).collect();
        // STEP1 + IEFBR14 = 2 function tokens
        assert_eq!(fn_tokens.len(), 2, "Expected 2 function tokens in IF body");
    }

    // ── Mixed scenarios ───────────────────────────────────

    #[test]
    fn test_jcl_with_comment_and_params() {
        let source = "//MYJOB JOB\n//* Comment\n//STEP1 EXEC PGM=X\n";
        let tokens = tokens_for(source);
        assert_eq!(tokens.len(), 7);

        let comment_token = tokens[2];
        assert_eq!(comment_token.0, 1, "Comment on line 1");
        assert_eq!(comment_token.3, C, "Comment token type");
    }

    #[test]
    fn test_jcl_with_positional_param() {
        let tokens = tokens_for("//MYJOB JOB (ACCT,'Prog')");
        // "//MYJOB JOB (ACCT,'Prog')"
        // MYJOB(NS) JOB(K) 'Prog'(S)
        assert_eq!(tokens.len(), 3);
        assert_token_at(&tokens, 2, 0, 18, 6, S);
    }

    #[test]
    fn test_jcl_with_inline_data() {
        let tokens = tokens_for("//DD1 DD *\nsome data\n//DD2 DD DUMMY");
        // DD1(V) DD(K) | DD2(V) DD(K)
        assert_eq!(tokens.len(), 4);
    }

    #[test]
    fn test_sysout_star_semantic_tokens() {
        // SYSOUT=* should highlight SYSOUT as Property and not break
        // the semantic token stream. The '*' value itself is not highlighted
        // (bare identifier values without '&' produce no tokens).
        let tokens = tokens_for("//SYSOUT DD SYSOUT=*");
        // DD: SYSOUT(V) DD(K) SYSOUT(PR)
        assert_eq!(tokens.len(), 3);
        assert_token_at(&tokens, 0, 0, 2, 6, V);
        assert_token_at(&tokens, 1, 0, 9, 2, K);
        assert_token_at(&tokens, 2, 0, 12, 6, PR);
    }

    #[test]
    fn test_sysout_alpha_semantic_tokens() {
        // SYSOUT=A should highlight identically
        let tokens = tokens_for("//SYSOUT DD SYSOUT=A");
        assert_eq!(tokens.len(), 3);
        assert_token_at(&tokens, 0, 0, 2, 6, V);
        assert_token_at(&tokens, 1, 0, 9, 2, K);
        assert_token_at(&tokens, 2, 0, 12, 6, PR);
    }

    #[test]
    fn test_parameter_keyword_known_list() {
        let tokens = tokens_for("//MYJOB JOB MSGLEVEL=(1,1),CLASS=A,NOTIFY=&SYSUID");
        assert_eq!(tokens.len(), 6);
        assert_token_at(&tokens, 2, 0, 12, 8, PR);  // MSGLEVEL
        assert_token_at(&tokens, 3, 0, 27, 5, PR);  // CLASS
        assert_token_at(&tokens, 4, 0, 35, 6, PR);  // NOTIFY
        assert_token_at(&tokens, 5, 0, 42, 7, PA);  // &SYSUID
    }

    // ── Variable outside string ───────────────────────────

    #[test]
    fn test_variable_outside_string() {
        let tokens = tokens_for("//STEP1 EXEC PGM=IEFBR14,COND=(0,NE)");
        assert_eq!(tokens.len(), 5);
        assert_token_at(&tokens, 0, 0, 2, 5, FN);
        assert_token_at(&tokens, 1, 0, 8, 4, K);
        assert_token_at(&tokens, 2, 0, 13, 3, PR);
        assert_token_at(&tokens, 3, 0, 17, 7, FN);
        assert_token_at(&tokens, 4, 0, 25, 4, PR);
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

    #[test]
    fn test_source_line_index_resolve_offset() {
        let idx = SourceLineIndex::new("//JOB1 JOB\n//STEP1 EXEC");
        // Offset 13 = 'S' in STEP1 (line 1, col 2)
        let (line, col) = idx.resolve_offset(13);
        assert_eq!(line, 1, "STEP1 is on line 1");
        assert_eq!(col, 2, "STEP1 starts at column 2");
    }

    #[test]
    fn test_source_line_index_resolve_offset_line_start() {
        let idx = SourceLineIndex::new("//JOB1 JOB\n//STEP1 EXEC");
        // "//JOB1 JOB" is 10 bytes, \n is at offset 10 (still line 0).
        // Line 1 (the //STEP1 line) starts at offset 11.
        let (line, col) = idx.resolve_offset(11);
        assert_eq!(line, 1, "Line 1");
        assert_eq!(col, 0, "Start of line");
    }

    #[test]
    fn test_source_line_index_resolve_offset_first_line() {
        let idx = SourceLineIndex::new("//JOB1 JOB");
        let (line, col) = idx.resolve_offset(0);
        assert_eq!(line, 0);
        assert_eq!(col, 0);
    }
}
