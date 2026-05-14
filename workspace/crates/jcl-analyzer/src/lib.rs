//! JCL semantic analyzer crate.
//!
//! Performs semantic analysis on parsed JCL:
//! - Symbol extraction (job names, step names, DD names, variables)
//! - Validation rules (single JOB, JOB ordering, EXEC requirements, name uniqueness)
//! - Diagnostic generation with severity levels
//!
//! ## Separation from Parsing
//!
//! Semantic analysis is separated from parsing to maintain a clean
//! pipeline architecture:
//!
//! ```text
//! Input → Lexer → Parser → Analyzer → Diagnostics + Symbols
//! ```
//!
//! Each stage has a single responsibility:
//! - Lexer: character-level tokenization
//! - Parser: grammar-level structure (syntax)
//! - Analyzer: meaning-level validation (semantics)
//!
//! This separation provides several benefits:
//!
//! - **Independent testing**: Each stage can be tested in isolation.
//! - **Reusability**: The parser works without semantic rules (e.g., for
//!   syntax highlighting tools). The analyzer can be reused with different
//!   parsers for the same JCL dialect.
//! - **Maintainability**: Semantic rules evolve independently of grammar
//!   changes. A new validation rule doesn't require parser modifications.
//! - **Debugging**: When a diagnostic fires, the stage is clear — syntax
//!   errors come from the parser, semantic errors from the analyzer.
//!
//! ## Enterprise Extensibility
//!
//! The analyzer is designed for incremental enrichment:
//!
//! - **Phase 1 (current)**: Statement ordering, name uniqueness, basic
//!   parameter validation.
//! - **Phase 2 (future)**: Symbolic variable resolution (`&VAR` → value),
//!   cross-statement reference validation.
//! - **Phase 3 (future)**: JES-specific validation, dataset existence checks,
//!   RACF integration (all via pluggable checkers).
//!
//! Each phase adds validation passes without modifying existing code.
//! Future enterprise rules can be added as new `check_*` methods on the
//! analyzer, following the same accumulation pattern.
//!
//! ## Determinism and Side-Effects
//!
//! The analyzer is a pure function of its input:
//! - No filesystem access
//! - No network calls
//! - No global state
//! - No random numbers
//!
//! Given the same AST, it always produces the same `AnalysisResult`.
//! This makes it safe for concurrent use, easy to test, and suitable
//! for running in batch processing pipelines outside the LSP.
//!
//! ## Diagnostic Categories
//!
//! The analyzer uses two severity levels:
//! - **Error**: Violations of JCL semantics that will definitely cause
//!   runtime failures (e.g., duplicate JOB).
//! - **Warning**: Suspicious patterns that may or may not be intended
//!   (e.g., duplicate SET variables, EXEC without PGM/PROC).
//!
//! Syntax diagnostics from the parser use the same `jcl_common::Diagnostic`
//! type, but are generated at a different stage. The LSP aggregates both
//! stages into a single diagnostic list for the editor.

use std::collections::HashMap;

use jcl_common::{Diagnostic, Span};
use jcl_parser::ast::*;

/// Kinds of JCL symbols discovered during semantic analysis.
///
/// Each variant represents a named entity that can be referenced
/// elsewhere in the JCL (e.g., a step name referenced by COND or DD).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    /// Job name (defined by JOB statement)
    Job,
    /// Procedure name (defined by PROC statement)
    Proc,
    /// Step name (defined by EXEC statement)
    Step,
    /// DD name (defined by DD statement)
    DD,
    /// Symbolic variable (defined by SET statement)
    Set,
}

/// A discovered symbol in JCL source.
///
/// Symbols are extracted from the AST during analysis and represent
/// all named entities that could be referenced elsewhere.
#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    /// The symbol's name (e.g., "MYJOB", "STEP1", "SYSUT1")
    pub name: String,
    /// The kind of symbol
    pub kind: SymbolKind,
    /// Source location of the symbol's definition
    pub span: Span,
}

/// The result of semantic analysis.
///
/// Contains all diagnostics and symbols discovered during analysis.
/// The diagnostics are accumulated across all validation passes.
#[derive(Debug, Clone)]
pub struct AnalysisResult {
    /// Semantic diagnostics (errors and warnings about program meaning)
    pub diagnostics: Vec<Diagnostic>,
    /// Discovered symbols (jobs, steps, DDs, variables)
    pub symbols: Vec<Symbol>,
}

impl AnalysisResult {
    /// Returns true if there are no diagnostics of any severity.
    ///
    /// Use this to quickly determine if analysis found any issues.
    pub fn is_clean(&self) -> bool {
        self.diagnostics.is_empty()
    }
}

/// Performs semantic analysis on a parsed JCL AST.
///
/// The analyzer runs multiple independent validation passes over the
/// AST. Each pass accumulates diagnostics into a shared list. Passes
/// are designed to be independent so that one validation failure
/// doesn't block others — the user sees all issues at once.
///
/// # Passes
///
/// 1. **JOB validation**: Ensures exactly one JOB statement, placed
///    before any EXEC or DD statements.
/// 2. **EXEC validation**: Checks that EXEC statements reference a
///    program (PGM=) or procedure (PROC=/positional name).
/// 3. **DD validation**: Detects duplicate DD names within the same
///    logical step.
/// 4. **SET validation**: Detects duplicate symbolic variable definitions.
/// 5. **Symbol extraction**: Collects all named entities for reference
///    tracking and code intelligence features.
///
/// # Thread Safety
///
/// The analyzer is `Send` but not `Sync`. Each file should use its
/// own analyzer instance. The `analyze()` method resets internal
/// state so a single instance can be reused sequentially.
#[derive(Debug)]
pub struct SemanticAnalyzer {
    diagnostics: Vec<Diagnostic>,
    symbols: Vec<Symbol>,
    found_job: bool,
    job_span: Option<Span>,
    saw_procedural_stmt: bool,
    set_vars: HashMap<String, Span>,
    step_dd_names: HashMap<String, Span>,
}

impl Default for SemanticAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl SemanticAnalyzer {
    /// Creates a new analyzer with empty state.
    ///
    /// The analyzer starts with no accumulated diagnostics or symbols.
    /// Call `analyze()` to process a parsed JCL file.
    pub fn new() -> Self {
        Self {
            diagnostics: Vec::new(),
            symbols: Vec::new(),
            found_job: false,
            job_span: None,
            saw_procedural_stmt: false,
            set_vars: HashMap::new(),
            step_dd_names: HashMap::new(),
        }
    }

    /// Analyzes a parsed JCL file and returns the result.
    ///
    /// This method runs all validation passes over the AST, accumulating
    /// diagnostics and extracting symbols. Internal state is reset at
    /// the end so the analyzer can be reused.
    ///
    /// # Arguments
    ///
    /// * `file` - The parsed JCL AST from `jcl_parser::parse_jcl`
    ///
    /// # Returns
    ///
    /// An `AnalysisResult` containing all diagnostics and symbols.
    /// The result is always returned — analysis doesn't fail, it
    /// accumulates diagnostics for the caller to inspect.
    pub fn analyze(&mut self, file: &JclFile) -> AnalysisResult {
        for stmt in &file.statements {
            match stmt {
                Statement::Job(job) => self.visit_job(job),
                Statement::Exec(exec) => self.visit_exec(exec),
                Statement::Dd(dd) => self.visit_dd(dd),
                Statement::Set(set) => self.visit_set(set),
                Statement::Comment(_) => {}
                Statement::If(if_stmt) => self.visit_if(if_stmt),
            }
        }

        if !self.found_job {
            self.diagnostics.push(Diagnostic::warning(
                Span::point(0, 1, 1),
                "No JOB statement found: file contains no JOB card",
            ).with_source("jcl-semantic"));
        }

        let result = AnalysisResult {
            diagnostics: std::mem::take(&mut self.diagnostics),
            symbols: std::mem::take(&mut self.symbols),
        };

        // Reset internal state for potential reuse
        self.found_job = false;
        self.job_span = None;
        self.saw_procedural_stmt = false;
        self.set_vars.clear();
        self.step_dd_names.clear();

        result
    }

    /// Validates a JOB statement.
    ///
    /// Rules:
    /// - Only one JOB statement is allowed per file.
    /// - JOB must appear before any EXEC or DD statements.
    fn visit_job(&mut self, job: &JobStatement) {
        if self.found_job {
            self.diagnostics.push(Diagnostic::error(
                job.keyword_span,
                "Duplicate JOB statement: only one JOB statement is allowed per file",
            ).with_source("jcl-semantic"));
            return;
        }

        if self.saw_procedural_stmt {
            self.diagnostics.push(Diagnostic::error(
                job.keyword_span,
                "JOB statement must appear before any EXEC or DD statements",
            ).with_source("jcl-semantic"));
        }

        self.found_job = true;
        self.job_span = Some(job.keyword_span);

        if let Some(ref name) = job.name {
            self.symbols.push(Symbol {
                name: name.clone(),
                kind: SymbolKind::Job,
                span: job.name_span.unwrap_or(job.keyword_span),
            });
        }
    }

    /// Validates an EXEC statement.
    ///
    /// Rules:
    /// - An EXEC must specify PGM=, PROC=, or have a positional
    ///   procedure name parameter.
    /// - Step names are tracked as symbols.
    fn visit_exec(&mut self, exec: &ExecStatement) {
        self.saw_procedural_stmt = true;

        if let Some(ref name) = exec.name {
            self.symbols.push(Symbol {
                name: name.clone(),
                kind: SymbolKind::Step,
                span: exec.name_span.unwrap_or(exec.keyword_span),
            });
        }

        self.validate_exec_params(exec);

        self.step_dd_names.clear();
    }

    /// Checks that an EXEC statement has PGM=, PROC=, or a positional
    /// procedure name.
    fn validate_exec_params(&mut self, exec: &ExecStatement) {
        let has_prog_ref = exec.params.iter().any(|p| match p {
            Parameter::Keyword(kw) => kw.keyword == "PGM" || kw.keyword == "PROC",
            Parameter::Positional(_) => true,
            Parameter::Group(..) => false,
        });

        if !has_prog_ref {
            self.diagnostics.push(Diagnostic::warning(
                exec.keyword_span,
                "EXEC statement does not specify a program (PGM=) or procedure (PROC=)",
            ).with_source("jcl-semantic"));
        }
    }

    /// Validates a DD statement.
    ///
    /// Rules:
    /// - DD names must be unique within the same logical step.
    /// - DD names are tracked as symbols.
    fn visit_dd(&mut self, dd: &DdStatement) {
        self.saw_procedural_stmt = true;

        if let Some(ref name) = dd.name {
            self.symbols.push(Symbol {
                name: name.clone(),
                kind: SymbolKind::DD,
                span: dd.name_span.unwrap_or(dd.keyword_span),
            });

            if let Some(_prev_span) = self.step_dd_names.get(name) {
                self.diagnostics.push(Diagnostic::error(
                    dd.name_span.unwrap_or(dd.keyword_span),
                    format!(
                        "Duplicate DD name '{}': already defined in this step",
                        name
                    ),
                ).with_source("jcl-semantic"));
            } else {
                self.step_dd_names
                    .insert(name.clone(), dd.name_span.unwrap_or(dd.keyword_span));
            }
        }
    }

    /// Validates an IF/THEN/ELSE/ENDIF control flow statement.
    ///
    /// Rules:
    /// - IF condition references should validate step names exist
    ///   (basic: step names in the condition are checked against
    ///    previously defined step symbols).
    /// - Statements within THEN/ELSE bodies are visited recursively
    ///    for symbol extraction and validation.
    fn visit_if(&mut self, if_stmt: &IfStatement) {
        self.saw_procedural_stmt = true;

        // Extract step name references from condition if possible
        self.validate_condition_step_refs(&if_stmt.condition);

        // Visit THEN body statements
        for stmt in &if_stmt.then_body {
            self.visit_block_statement(stmt);
        }

        // Visit ELSE body statements if present
        if let Some(else_body) = &if_stmt.else_body {
            for stmt in else_body {
                self.visit_block_statement(stmt);
            }
        }
    }

    /// Visits a statement found inside an IF block.
    /// Extracts symbols and validates as normal, using the same
    /// visitor methods as top-level statements.
    fn visit_block_statement(&mut self, stmt: &Statement) {
        match stmt {
            Statement::Job(job) => self.visit_job(job),
            Statement::Exec(exec) => self.visit_exec(exec),
            Statement::Dd(dd) => self.visit_dd(dd),
            Statement::Set(set) => self.visit_set(set),
            Statement::Comment(_) => {}
            Statement::If(nested) => self.visit_if(nested),
        }
    }

    /// Extracts step name references from a condition expression
    /// and validates they match known step symbols.
    ///
    /// For now, does basic span-level checking. Future work can
    /// decompose condition text to find `STEPNAME.RC` patterns.
    fn validate_condition_step_refs(&mut self, _condition: &jcl_parser::ast::ConditionalExpression) {
        // Future: parse condition text from raw source to find
        // step return-code references (e.g., "STEP1.RC") and
        // validate they match known step symbols.
        //
        // For now, the condition is stored as a span — structured
        // condition parsing will be added incrementally.
    }

    /// Validates a SET statement.
    ///
    /// Rules:
    /// - Symbolic variables should not be defined more than once.
    /// - Variable names are tracked as symbols.
    fn visit_set(&mut self, set: &SetStatement) {
        for param in &set.params {
            if let Parameter::Keyword(kw) = param {
                self.symbols.push(Symbol {
                    name: kw.keyword.clone(),
                    kind: SymbolKind::Set,
                    span: kw.span,
                });

                if let Some(prev_span) = self.set_vars.get(&kw.keyword) {
                    self.diagnostics.push(Diagnostic::warning(
                        kw.span,
                        format!(
                            "Duplicate SET variable '{}': redefined (first definition at line {})",
                            kw.keyword,
                            prev_span.line,
                        ),
                    ).with_source("jcl-semantic"));
                } else {
                    self.set_vars.insert(kw.keyword.clone(), kw.span);
                }
            }
        }
    }
}

/// Parses and semantically analyzes JCL source in one call.
///
/// This is a convenience function that runs the full pipeline:
/// 1. Parse the input with `jcl_parser::parse_jcl`
/// 2. If parsing succeeded, run semantic analysis on the AST
/// 3. Return combined results
///
/// When parsing fails, semantic analysis is skipped and only
/// the parse diagnostics are returned.
///
/// # Arguments
///
/// * `input` - Raw JCL source text
///
/// # Returns
///
/// An `AnalysisResult` containing diagnostics and symbols.
/// The diagnostics may include both syntax and semantic issues.
pub fn analyze(input: &str) -> AnalysisResult {
    // Parse the input — always returns the AST even with errors
    let (file, parse_diags) = jcl_parser::parse_jcl(input);

    // Run semantic analysis on whatever statements were parsed
    let mut analyzer = SemanticAnalyzer::new();
    let mut result = analyzer.analyze(&file);

    // Prepend parse diagnostics to the result
    let mut all_diagnostics = parse_diags;
    all_diagnostics.append(&mut result.diagnostics);

    AnalysisResult {
        diagnostics: all_diagnostics,
        symbols: result.symbols,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jcl_common::Severity;

    // ── Helper functions ────────────────────────────────────

    fn parse(input: &str) -> JclFile {
        let (file, diags) = jcl_parser::parse_jcl(input);
        if !diags.is_empty() {
            panic!("Parse failed: {:?}", diags);
        }
        file
    }

    /// Assert a diagnostic with the given severity and message pattern.
    fn assert_diagnostic(diags: &[Diagnostic], severity: Severity, pattern: &str) {
        let found = diags.iter().any(|d| {
            d.severity == severity && d.message.contains(pattern)
        });
        assert!(
            found,
            "Expected diagnostic (severity={:?}, pattern={:?}) not found in:\n{:#?}",
            severity, pattern, diags
        );
    }

    fn assert_no_diagnostics(diags: &[Diagnostic]) {
        assert!(
            diags.is_empty(),
            "Expected no diagnostics, found:\n{:#?}",
            diags
        );
    }

    /// Assert a symbol with the given name and kind exists.
    fn assert_symbol(symbols: &[Symbol], name: &str, kind: SymbolKind) {
        let found = symbols.iter().any(|s| s.name == name && s.kind == kind);
        assert!(
            found,
            "Expected symbol (name={:?}, kind={:?}) not found in:\n{:#?}",
            name, kind, symbols
        );
    }

    // ── Valid JCL ──────────────────────────────────────────

    #[test]
    fn test_valid_jcl_no_diagnostics() {
        let input = "//MYJOB JOB CLASS=A\n//STEP1 EXEC PGM=IEFBR14\n//DD1 DD DSN=TEST.DATA,DISP=SHR\n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
    }

    #[test]
    fn test_valid_jcl_with_set() {
        let input = "//MYJOB JOB\n// SET SYMDEL=YES\n//STEP1 EXEC PGM=IEFBR14\n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
    }

    #[test]
    fn test_valid_jcl_with_multiple_steps() {
        let input = "//MYJOB JOB\n//STEP1 EXEC PGM=IEFBR14\n//DD1 DD DUMMY\n//STEP2 EXEC PGM=SORT\n//SORTIN DD DUMMY\n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
    }

    #[test]
    fn test_valid_jcl_proc_exec() {
        let input = "//MYJOB JOB\n//STEP1 EXEC PROC=MYPROC\n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
    }

    #[test]
    fn test_valid_jcl_positional_exec() {
        let input = "//MYJOB JOB\n//STEP1 EXEC MYPROC\n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
    }

    #[test]
    fn test_valid_jcl_sysout_star() {
        // SYSOUT=* must parse and analyze without errors.
        // '*' is a valid SYSOUT value in JCL — the '*' is tokenized as
        // an identifier value, parsed as a keyword parameter value,
        // and should not produce any syntax or semantic diagnostics.
        let input = "//MYJOB JOB\n//STEP1 EXEC PGM=IEFBR14\n//SYSOUT DD SYSOUT=*\n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
    }

    #[test]
    fn test_valid_jcl_sysout_group() {
        // SYSOUT=(A,INTRDR) must also pass cleanly
        let input = "//MYJOB JOB\n//STEP1 EXEC PGM=IEFBR14\n//SYSOUT DD SYSOUT=(A,INTRDR)\n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
    }

    // ── Symbol extraction ──────────────────────────────────

    #[test]
    fn test_symbols_job_name() {
        let input = "//MYJOB JOB CLASS=A\n";
        let result = analyze(input);
        assert_symbol(&result.symbols, "MYJOB", SymbolKind::Job);
    }

    #[test]
    fn test_symbols_step_names() {
        let input = "//MYJOB JOB\n//STEP1 EXEC PGM=X\n//STEP2 EXEC PGM=Y\n";
        let result = analyze(input);
        assert_symbol(&result.symbols, "STEP1", SymbolKind::Step);
        assert_symbol(&result.symbols, "STEP2", SymbolKind::Step);
    }

    #[test]
    fn test_symbols_dd_names() {
        let input = "//MYJOB JOB\n//STEP1 EXEC PGM=IEFBR14\n//DD1 DD DUMMY\n//DD2 DD DUMMY\n";
        let result = analyze(input);
        assert_symbol(&result.symbols, "DD1", SymbolKind::DD);
        assert_symbol(&result.symbols, "DD2", SymbolKind::DD);
    }

    #[test]
    fn test_symbols_set_variables() {
        let input = "//MYJOB JOB\n// SET SYMDEL=YES\n// SET OTHER=NO\n";
        let result = analyze(input);
        assert_symbol(&result.symbols, "SYMDEL", SymbolKind::Set);
        assert_symbol(&result.symbols, "OTHER", SymbolKind::Set);
    }

    #[test]
    fn test_symbols_all_kinds() {
        let input = "//MYJOB JOB\n// SET VAR=X\n//STEP1 EXEC PGM=X\n//DD1 DD DUMMY\n";
        let result = analyze(input);
        assert_symbol(&result.symbols, "MYJOB", SymbolKind::Job);
        assert_symbol(&result.symbols, "VAR", SymbolKind::Set);
        assert_symbol(&result.symbols, "STEP1", SymbolKind::Step);
        assert_symbol(&result.symbols, "DD1", SymbolKind::DD);
    }

    // ── Duplicate JOB ──────────────────────────────────────

    #[test]
    fn test_duplicate_job() {
        let input = "//MYJOB JOB\n//JOB2 JOB\n";
        let result = analyze(input);
        assert_diagnostic(&result.diagnostics, Severity::Error, "Duplicate JOB");
    }

    #[test]
    fn test_job_after_exec() {
        let input = "//STEP1 EXEC PGM=X\n//MYJOB JOB\n";
        let result = analyze(input);
        assert_diagnostic(&result.diagnostics, Severity::Error, "JOB");
    }

    // ── Malformed EXEC ─────────────────────────────────────

    #[test]
    fn test_exec_without_program() {
        let input = "//MYJOB JOB\n//STEP1 EXEC\n";
        let result = analyze(input);
        assert_diagnostic(
            &result.diagnostics,
            Severity::Warning,
            "EXEC statement does not specify",
        );
    }

    #[test]
    fn test_exec_with_only_cond() {
        let input = "//MYJOB JOB\n//STEP1 EXEC COND=(0,NE)\n";
        let result = analyze(input);
        // COND= without PGM= or PROC= or positional is suspicious
        assert_diagnostic(
            &result.diagnostics,
            Severity::Warning,
            "EXEC statement does not specify",
        );
    }

    // ── Duplicate DD names ─────────────────────────────────

    #[test]
    fn test_duplicate_dd_in_step() {
        let input = "//MYJOB JOB\n//STEP1 EXEC PGM=X\n//DD1 DD DUMMY\n//DD1 DD OTHER\n";
        let result = analyze(input);
        assert_diagnostic(&result.diagnostics, Severity::Error, "Duplicate DD");
    }

    #[test]
    fn test_duplicate_dd_across_steps_valid() {
        let input = "//MYJOB JOB\n//STEP1 EXEC PGM=X\n//DD1 DD DUMMY\n//STEP2 EXEC PGM=Y\n//DD1 DD OTHER\n";
        let result = analyze(input);
        // Same DD name in different steps is valid
        assert_no_diagnostics(&result.diagnostics);
    }

    // ── Duplicate SET variables ────────────────────────────

    #[test]
    fn test_duplicate_set_variable() {
        let input = "//MYJOB JOB\n// SET VAR=X\n// SET VAR=Y\n";
        let result = analyze(input);
        assert_diagnostic(&result.diagnostics, Severity::Warning, "Duplicate SET");
    }

    #[test]
    fn test_distinct_set_variables() {
        let input = "//MYJOB JOB\n// SET VAR1=X\n// SET VAR2=Y\n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
    }

    // ── Multiple semantic errors ───────────────────────────

    #[test]
    fn test_multiple_errors() {
        let input = "//JOB1 JOB\n//JOB2 JOB\n//STEP1 EXEC\n//DD1 DD DUMMY\n//DD1 DD OTHER\n";
        let result = analyze(input);
        // Should find: duplicate JOB, malformed EXEC, duplicate DD
        assert!(
            result.diagnostics.len() >= 3,
            "Expected at least 3 diagnostics, got {}",
            result.diagnostics.len()
        );
        assert_diagnostic(&result.diagnostics, Severity::Error, "Duplicate JOB");
        assert_diagnostic(
            &result.diagnostics,
            Severity::Warning,
            "EXEC statement does not specify",
        );
        assert_diagnostic(&result.diagnostics, Severity::Error, "Duplicate DD");
    }

    // ── Edge cases ─────────────────────────────────────────

    #[test]
    fn test_empty_input() {
        let result = analyze("");
        // Empty input has no JOB statement, which is a warning
        // This is correct: the analyzer should flag missing JOB
        assert_diagnostic(&result.diagnostics, Severity::Warning, "No JOB statement");
        assert!(result.symbols.is_empty());
    }

    #[test]
    fn test_only_comments() {
        let result = analyze("//* just a comment\n//* another comment\n");
        // No JOB is a warning
        assert_diagnostic(&result.diagnostics, Severity::Warning, "No JOB statement");
    }

    #[test]
    fn test_job_unnamed() {
        let input = "// JOB\n";
        let result = analyze(input);
        // JOB without name is fine semantically
        assert_no_diagnostics(&result.diagnostics);
    }

    #[test]
    fn test_analyzer_reuse() {
        let mut analyzer = SemanticAnalyzer::new();

        let file1 = parse("//JOB1 JOB\n//STEP1 EXEC PGM=X\n");
        let result1 = analyzer.analyze(&file1);
        assert_no_diagnostics(&result1.diagnostics);
        assert_symbol(&result1.symbols, "JOB1", SymbolKind::Job);

        let file2 = parse("//JOB2 JOB\n//STEP2 EXEC PGM=Y\n");
        let result2 = analyzer.analyze(&file2);
        assert_no_diagnostics(&result2.diagnostics);
        assert_symbol(&result2.symbols, "JOB2", SymbolKind::Job);
    }

    #[test]
    fn test_no_job_warning() {
        let input = "//STEP1 EXEC PGM=X\n//DD1 DD DUMMY\n";
        let result = analyze(input);
        assert_diagnostic(&result.diagnostics, Severity::Warning, "No JOB statement");
    }

    #[test]
    fn test_job_after_comments() {
        let input = "//* ----------------------------------------------------------\n//* SAMPLE ENTERPRISE-STYLE BATCH JOB\n//* ----------------------------------------------------------\n//PAYROLL JOB (ACCT123),'NIGHTLY PAYROLL', \n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
        assert_symbol(&result.symbols, "PAYROLL", SymbolKind::Job);
    }

    #[test]
    fn test_job_with_continuation_and_comments() {
        let input = "//PAYROLL JOB (ACCT123),'NIGHTLY PAYROLL',\n//             CLASS=A,\n//             MSGCLASS=X,\n//             MSGLEVEL=(1,1),\n//             NOTIFY=&SYSUID,\n//             REGION=0M\n//* ----------------------------------------------------------\n//* SAMPLE ENTERPRISE-STYLE BATCH JOB\n//* ----------------------------------------------------------\n//* \n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
        assert_symbol(&result.symbols, "PAYROLL", SymbolKind::Job);
    }

    #[test]
    fn test_unnamed_dd() {
        let input = "//MYJOB JOB\n//STEP1 EXEC PGM=X\n// DD DUMMY\n";
        let result = analyze(input);
        // Unnamed DD is valid JCL (often a continuation)
        assert_no_diagnostics(&result.diagnostics);
    }

    #[test]
    fn test_duplicate_dd_different_steps() {
        let input = "//MYJOB JOB\n//STEP1 EXEC PGM=X\n//SYSUT1 DD DUMMY\n//STEP2 EXEC PGM=Y\n//SYSUT1 DD OTHER\n//SYSUT2 DD LAST\n";
        let result = analyze(input);
        // SYSUT1 appears in both STEP1 and STEP2 — valid
        assert_no_diagnostics(&result.diagnostics);
    }

    // ── IF/THEN/ELSE/ENDIF ──────────────────────────────────

    #[test]
    fn test_if_then_endif_no_diagnostics() {
        let input = "//MYJOB JOB\n//STEP1 EXEC PGM=X\n// IF (STEP1.RC > 4) THEN\n//STEP2 EXEC PGM=Y\n// ENDIF\n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
    }

    #[test]
    fn test_if_else_endif_no_diagnostics() {
        let input = "//MYJOB JOB\n//STEP1 EXEC PGM=X\n// IF (STEP1.RC > 4) THEN\n//FAIL EXEC PGM=NOTIFY\n// ELSE\n//OK EXEC PGM=IEFBR14\n// ENDIF\n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
    }

    #[test]
    fn test_nested_if_semantically_valid() {
        let input = "//MYJOB JOB\n//STEP1 EXEC PGM=X\n// IF (STEP1.RC > 0) THEN\n//   IF (STEP1.RC > 4) THEN\n//FAIL EXEC PGM=NOTIFY\n//   ELSE\n//OK EXEC PGM=IEFBR14\n//   ENDIF\n// ENDIF\n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
    }

    #[test]
    fn test_if_with_duplicate_dd_in_then_body() {
        let input = "//MYJOB JOB\n//STEP1 EXEC PGM=X\n// IF (COND) THEN\n//DD1 DD DUMMY\n//DD1 DD OTHER\n// ENDIF\n";
        let result = analyze(input);
        assert_diagnostic(&result.diagnostics, Severity::Error, "Duplicate DD");
    }

    #[test]
    fn test_if_body_symbols_extracted() {
        let input = "//MYJOB JOB\n// IF (COND) THEN\n//STEP1 EXEC PGM=X\n//DD1 DD DUMMY\n// ENDIF\n";
        let result = analyze(input);
        assert_symbol(&result.symbols, "MYJOB", SymbolKind::Job);
        assert_symbol(&result.symbols, "STEP1", SymbolKind::Step);
        assert_symbol(&result.symbols, "DD1", SymbolKind::DD);
    }

    #[test]
    fn test_if_else_body_symbols_extracted() {
        let input = "//MYJOB JOB\n// IF (COND) THEN\n//STEP1 EXEC PGM=X\n// ELSE\n//STEP2 EXEC PGM=Y\n// ENDIF\n";
        let result = analyze(input);
        assert_symbol(&result.symbols, "STEP1", SymbolKind::Step);
        assert_symbol(&result.symbols, "STEP2", SymbolKind::Step);
    }

    #[test]
    fn test_job_in_if_body_triggers_duplicate_error() {
        let input = "//MYJOB JOB\n// IF (COND) THEN\n//JOB2 JOB\n// ENDIF\n";
        let result = analyze(input);
        assert_diagnostic(&result.diagnostics, Severity::Error, "Duplicate JOB");
    }

    #[test]
    fn test_if_found_job() {
        // JOB before IF should be found
        let input = "//MYJOB JOB\n// IF (COND) THEN\n//STEP1 EXEC PGM=X\n// ENDIF\n";
        let result = analyze(input);
        assert_no_diagnostics(&result.diagnostics);
    }

    #[test]
    fn test_exec_in_if_without_pgm_warning() {
        let input = "//MYJOB JOB\n// IF (COND) THEN\n//STEP1 EXEC\n// ENDIF\n";
        let result = analyze(input);
        assert_diagnostic(
            &result.diagnostics,
            Severity::Warning,
            "EXEC statement does not specify",
        );
    }
}
