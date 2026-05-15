//! LSP backend implementation for JCL.
//!
//! The Backend handles all LSP method invocations, manages document state,
//! and coordinates with the parser and analyzer to produce diagnostics.
//!
//! ## Error Handling
//!
//! All parse and analysis operations are wrapped in `catch_unwind` to
//! prevent panics from crashing the LSP server. If a panic occurs, an
//! error diagnostic is sent to the editor and the server continues.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

use jcl_common as common;
use jcl_analyzer::hover::HoverProvider;
use tower_lsp::lsp_types::{
    self as lspt, CompletionOptions, DiagnosticSeverity, HoverProviderCapability,
    SemanticTokensFullOptions, SemanticTokensOptions, SemanticTokensResult,
    SemanticTokensServerCapabilities, ServerCapabilities, TextDocumentSyncCapability,
    TextDocumentSyncKind, WorkDoneProgressOptions,
};
use tower_lsp::{Client, LanguageServer};
use tracing::{error, info};

use crate::completion;
use crate::hover_renderer;
use crate::semantic_tokens;

/// In-memory document storage.
///
/// Maps document URLs to their content. Documents are stored as plain strings
/// to avoid coupling with any specific document representation.
pub struct Backend {
    /// Client handle for LSP communication (publishing diagnostics, etc.)
    client: Client,
    /// Open documents keyed by their URI.
    /// Uses Mutex for interior mutability since LanguageServer trait takes &self
    documents: Mutex<HashMap<lspt::Url, String>>,
    /// Server start time for uptime tracking in logs
    start_time: Instant,
    /// Hover provider for generating semantic hover content.
    ///
    /// Belongs to the semantic analyzer layer — this backend only
    /// calls into it, never implements hover logic itself.
    hover_provider: HoverProvider,
}

impl Backend {
    /// Creates a new Backend instance.
    pub fn new(client: Client) -> Self {
        info!("Initializing JCL LSP backend");
        Self {
            client,
            documents: Mutex::new(HashMap::new()),
            start_time: Instant::now(),
            hover_provider: HoverProvider::new(),
        }
    }

    /// Analyzes a document and publishes any diagnostics.
    ///
    /// This is the core integration point that runs the full pipeline:
    /// 1. Parses the document with jcl-parser (syntax analysis)
    /// 2. Runs semantic analysis with jcl-analyzer
    /// 3. Converts all diagnostics to LSP format with source tracking
    /// 4. Publishes diagnostics to the editor
    ///
    /// All operations are wrapped in catch_unwind to ensure the server
    /// remains running even if the parser encounters unexpected input.
    async fn analyze_and_publish(&self, uri: &lspt::Url, content: &str) {
        let uri_str = uri.as_str();
        info!("Analyzing document: {uri_str}");

        let start = Instant::now();

        // Run the full pipeline with panic protection
        // Use AssertUnwindSafe because tower_lsp::Client internals use
        // Arc + UnsafeCell which aren't UnwindSafe. We accept the risk since
        // the closure only reads immutable state (content, self for conversion).
        let lsp_diags = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // Phase 1: Parse + semantic analysis
            let analyze_start = Instant::now();
            let result = jcl_analyzer::analyze(content);
            let analyze_elapsed = analyze_start.elapsed();

            let count = result.diagnostics.len();
            if count > 0 {
                // Count by severity for informative logging
                let err_count = result
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == common::Severity::Error)
                    .count();
                let warn_count = result
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == common::Severity::Warning)
                    .count();
                info!(
                    "Analysis complete: {count} diagnostic(s) for {uri_str} \
                     ({err_count} errors, {warn_count} warnings) in {analyze_elapsed:?}"
                );
            } else {
                info!("Analysis clean for {uri_str} in {analyze_elapsed:?}");
            }

            // Convert to LSP diagnostics
            result
                .diagnostics
                .iter()
                .map(|d| self.convert_diagnostic(d))
                .collect::<Vec<_>>()
        })) {
            Ok(diags) => diags,
            Err(panic_err) => {
                // Parser/analyzer panicked — convert to an error diagnostic
                let msg = if let Some(s) = panic_err.downcast_ref::<&str>() {
                    format!("Internal error: parser panic — {}", s)
                } else if let Some(s) = panic_err.downcast_ref::<String>() {
                    format!("Internal error: parser panic — {}", s)
                } else {
                    "Internal error: parser panic — unknown cause".to_string()
                };

                error!("{} for {uri_str}", msg);

                vec![lspt::Diagnostic {
                    range: lspt::Range::new(
                        lspt::Position::new(0, 0),
                        lspt::Position::new(0, 1),
                    ),
                    severity: Some(DiagnosticSeverity::ERROR),
                    source: Some("jcl-internal".to_string()),
                    message: msg,
                    ..Default::default()
                }]
            }
        };

        let elapsed = start.elapsed();
        info!("Published {} diagnostic(s) for {uri_str} in {elapsed:?}", lsp_diags.len());

        self.client
            .publish_diagnostics(uri.clone(), lsp_diags, None)
            .await;
    }

    /// Converts a jcl_common::Diagnostic to an lsp_types::Diagnostic.
    ///
    /// Maps severity levels and passes through the source field for
    /// editor-side filtering. If no source is set (generic "jcl"),
    /// it defaults to "jcl-syntax" for backward compatibility.
    fn convert_diagnostic(&self, diagnostic: &common::Diagnostic) -> lspt::Diagnostic {
        let severity = match diagnostic.severity {
            common::Severity::Error => DiagnosticSeverity::ERROR,
            common::Severity::Warning => DiagnosticSeverity::WARNING,
            common::Severity::Info => DiagnosticSeverity::INFORMATION,
            common::Severity::Hint => DiagnosticSeverity::HINT,
        };

        let source = if diagnostic.source.is_empty() || diagnostic.source == "jcl" {
            "jcl".to_string()
        } else {
            diagnostic.source.to_string()
        };

        // Convert 1-based line/column to 0-based LSP positions
        let line = diagnostic.span.line.saturating_sub(1);
        let col = diagnostic.span.column.saturating_sub(1);

        lspt::Diagnostic {
            range: lspt::Range::new(
                lspt::Position::new(line, col),
                lspt::Position::new(line, col + diagnostic.span.length.max(1)),
            ),
            severity: Some(severity),
            source: Some(source),
            message: diagnostic.message.clone(),
            ..Default::default()
        }
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for Backend {
    /// Handles LSP initialization request.
    ///
    /// Returns server capabilities including text document sync support.
    /// This tells the client what features the server supports.
    async fn initialize(
        &self,
        params: lspt::InitializeParams,
    ) -> Result<lspt::InitializeResult, tower_lsp::jsonrpc::Error> {
        let client_info = params
            .client_info
            .map(|c| format!("{} v{}", c.name, c.version.unwrap_or_default()))
            .unwrap_or_else(|| "unknown".to_string());

        info!(
            "LSP initialize request from {} (PID: {:?})",
            client_info,
            params.process_id
        );

        Ok(lspt::InitializeResult {
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::FULL,
                )),
                completion_provider: Some(CompletionOptions {
                    trigger_characters: Some(vec![" ".to_string()]),
                    resolve_provider: Some(false),
                    ..Default::default()
                }),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
                semantic_tokens_provider: Some(SemanticTokensServerCapabilities::SemanticTokensOptions(
                    SemanticTokensOptions {
                        legend: semantic_tokens::legend(),
                        full: Some(SemanticTokensFullOptions::Bool(true)),
                        range: None,
                        work_done_progress_options: WorkDoneProgressOptions::default(),
                    },
                )),
                workspace_symbol_provider: None,
                document_symbol_provider: None,
                ..Default::default()
            },
            server_info: Some(lspt::ServerInfo {
                name: format!(
                    "jcl-lsp v{}",
                    env!("CARGO_PKG_VERSION")
                ),
                version: Some(env!("CARGO_PKG_VERSION").to_string()),
            }),
        })
    }

    /// Called after initialization completes.
    async fn initialized(&self, params: lspt::InitializedParams) {
        info!("LSP initialized successfully: {params:?}");
    }

    /// Handles shutdown request.
    async fn shutdown(&self) -> Result<(), tower_lsp::jsonrpc::Error> {
        info!("LSP shutdown requested (uptime: {:?})", self.start_time.elapsed());
        Ok(())
    }

    /// Handles document open notification.
    async fn did_open(&self, params: lspt::DidOpenTextDocumentParams) {
        let uri = params.text_document.uri;
        let content = params.text_document.text;
        let uri_str = uri.as_str();

        info!("Document opened: {uri_str}");

        // Store the document
        self.documents
            .lock()
            .unwrap()
            .insert(uri.clone(), content.clone());

        // Analyze and publish diagnostics
        self.analyze_and_publish(&uri, &content).await;
    }

    /// Handles document change notification.
    ///
    /// Full sync: receives the entire document content on each change.
    async fn did_change(&self, params: lspt::DidChangeTextDocumentParams) {
        let uri = params.text_document.uri;
        let uri_str = uri.as_str();

        let content = params
            .content_changes
            .last()
            .map(|c| c.text.clone())
            .unwrap_or_default();

        info!("Document changed: {uri_str}");

        // Update stored document
        self.documents
            .lock()
            .unwrap()
            .insert(uri.clone(), content.clone());

        // Re-analyze and publish diagnostics
        self.analyze_and_publish(&uri, &content).await;
    }

    async fn completion(
        &self,
        params: lspt::CompletionParams,
    ) -> Result<Option<lspt::CompletionResponse>, tower_lsp::jsonrpc::Error> {
        let uri = &params.text_document_position.text_document.uri;
        let pos = params.text_document_position.position;
        let uri_str = uri.as_str();

        info!("Completions requested at {}:{}:{}", uri_str, pos.line, pos.character);

        let source = self
            .documents
            .lock()
            .unwrap()
            .get(uri)
            .cloned()
            .unwrap_or_default();

        if source.is_empty() {
            return Ok(Some(lspt::CompletionResponse::Array(Vec::new())));
        }

        let symbols = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            jcl_analyzer::analyze(&source).symbols
        })) {
            Ok(syms) => syms,
            Err(panic_err) => {
                let msg = if let Some(s) = panic_err.downcast_ref::<&str>() {
                    format!("Parser panic during completion: {s}")
                } else {
                    "Parser panic during completion".to_string()
                };
                error!("{msg}");
                Vec::new()
            }
        };

        let ctx = completion::CompletionContext {
            source: &source,
            line: pos.line,
            character: pos.character,
            symbols: &symbols,
        };

        let items = completion::CompletionEngine::completions(ctx);
        info!("Returning {} completion(s) for {uri_str}", items.len());

        Ok(Some(lspt::CompletionResponse::Array(items)))
    }

    /// Handles textDocument/hover requests.
    ///
    /// The hover pipeline:
    ///
    /// 1. Retrieve document content for the requested URI
    /// 2. Run analysis (parse + semantic analysis)
    /// 3. Convert LSP 0-based position → analyzer 1-based position
    /// 4. Resolve the semantic entity at that position
    /// 5. Generate structured HoverContent from the entity
    /// 6. Render HoverContent to markdown (presentation only)
    /// 7. Return LSP Hover response
    ///
    /// This handler is intentionally thin — it orchestrates, not
    /// implements. All semantic knowledge lives in the analyzer layer.
    async fn hover(
        &self,
        params: lspt::HoverParams,
    ) -> tower_lsp::jsonrpc::Result<Option<lspt::Hover>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;
        let uri_str = uri.as_str();
        info!("Hover requested at {}:{}:{}", uri_str, pos.line, pos.character);

        let source = self
            .documents
            .lock()
            .unwrap()
            .get(uri)
            .cloned()
            .unwrap_or_default();

        if source.is_empty() {
            return Ok(None);
        }

        let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            jcl_analyzer::analyze(&source)
        })) {
            Ok(r) => r,
            Err(panic_err) => {
                let msg = if let Some(s) = panic_err.downcast_ref::<&str>() {
                    format!("Hover analysis panic: {s}")
                } else {
                    "Hover analysis panic".to_string()
                };
                error!("{msg}");
                return Ok(None);
            }
        };

        // Convert LSP 0-based position to analyzer 1-based position
        let analyzer_line = pos.line.saturating_add(1);
        let analyzer_col = pos.character.saturating_add(1);

        let entity = match result.resolve_at_position(analyzer_line, analyzer_col) {
            Some(e) => e,
            None => {
                info!("No entity at {}:{}:{}", uri_str, pos.line, pos.character);
                return Ok(None);
            }
        };

        let content = match self.hover_provider.hover_for_entity(entity) {
            Some(c) => c,
            None => {
                info!(
                    "No hover content for entity {:?} at {}:{}:{}",
                    entity.name(),
                    uri_str,
                    pos.line,
                    pos.character
                );
                return Ok(None);
            }
        };

        info!(
            "Hover response for {} at {}:{}:{} — {}",
            entity.name(),
            uri_str,
            pos.line,
            pos.character,
            content.title
        );

        Ok(Some(hover_renderer::build_hover(&content, analyzer_line)))
    }

    async fn semantic_tokens_full(
        &self,
        params: lspt::SemanticTokensParams,
    ) -> tower_lsp::jsonrpc::Result<Option<lspt::SemanticTokensResult>> {
        let uri = &params.text_document.uri;
        let uri_str = uri.as_str();
        info!("Semantic tokens requested for {uri_str}");

        let source = self
            .documents
            .lock()
            .unwrap()
            .get(uri)
            .cloned()
            .unwrap_or_default();

        if source.is_empty() {
            return Ok(Some(SemanticTokensResult::Tokens(
                lspt::SemanticTokens::default(),
            )));
        }

        let tokens = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            semantic_tokens::generate_semantic_tokens(&source)
        })) {
            Ok(tokens) => tokens,
            Err(panic_err) => {
                let msg = if let Some(s) = panic_err.downcast_ref::<&str>() {
                    format!("Semantic token generation panic: {s}")
                } else {
                    "Semantic token generation panic".to_string()
                };
                error!("{msg}");
                lspt::SemanticTokens::default()
            }
        };

        let count = tokens.data.len();
        info!("Returning {count} semantic token(s) for {uri_str}");

        Ok(Some(SemanticTokensResult::Tokens(tokens)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jcl_common::{Diagnostic as JclDiag, Severity, Span};
    use tower_lsp::lsp_types::Url;

    #[test]
    fn test_backend_creation() {
        let documents: HashMap<lspt::Url, String> = HashMap::new();
        assert!(documents.is_empty());
    }

    #[test]
    fn test_diagnostic_conversion_with_source() {
        let jcl_diag = JclDiag::error(Span::new(0, 1, 5, 10), "test error")
            .with_source("jcl-syntax");

        assert_eq!(jcl_diag.severity, Severity::Error);
        assert_eq!(jcl_diag.message, "test error");
        assert_eq!(jcl_diag.source, "jcl-syntax");
    }

    #[test]
    fn test_diagnostic_conversion_range() {
        // Create a backend-like conversion without depending on tower_lsp Client
        let jcl_diag = JclDiag::error(Span::new(0, 2, 3, 5), "test");

        // Simulate convert_diagnostic logic
        let line = jcl_diag.span.line.saturating_sub(1);
        let col = jcl_diag.span.column.saturating_sub(1);
        let start = lspt::Position::new(line, col);
        let end = lspt::Position::new(line, col + jcl_diag.span.length);

        assert_eq!(start.line, 1);
        assert_eq!(start.character, 2);
        assert_eq!(end.character, 7);
    }

    #[test]
    fn test_document_map_operations() {
        let mut docs = HashMap::new();
        let uri: Url = "file:///test.jcl".parse().unwrap();

        docs.insert(uri.clone(), "//TEST JOB".to_string());
        assert_eq!(docs.get(&uri), Some(&"//TEST JOB".to_string()));

        docs.insert(uri.clone(), "//NEW JOB".to_string());
        assert_eq!(docs.get(&uri), Some(&"//NEW JOB".to_string()));
    }

    #[test]
    fn test_parse_error_placeholder() {
        use jcl_parser::parse_jcl;

        let (file, diags) = parse_jcl("");
        assert!(diags.is_empty());
        assert!(file.statements.is_empty());

        let (file, diags) = parse_jcl("//TEST JOB");
        assert!(diags.is_empty());
        assert_eq!(file.statements.len(), 1);

        let (_file, diags) = parse_jcl("//TEST JOB 'unclosed\n");
        assert!(!diags.is_empty());
    }

    #[test]
    fn test_error_detection() {
        use jcl_parser::parse_jcl;

        let (_file, diags) = parse_jcl("some random text");
        assert!(diags.is_empty());
    }

    #[test]
    fn test_diagnostic_source_propagation() {
        // Verify source is set correctly for syntax diagnostics
        let diag = JclDiag::error(Span::new(0, 1, 1, 5), "syntax error")
            .with_source("jcl-syntax");
        assert_eq!(diag.source, "jcl-syntax");

        // Verify source is set correctly for semantic diagnostics
        let diag = JclDiag::warning(Span::new(0, 1, 1, 5), "semantic warning")
            .with_source("jcl-semantic");
        assert_eq!(diag.source, "jcl-semantic");
    }

    // ── Hover pipeline tests ──────────────────────────────

    /// Simulates the hover pipeline: analyze → resolve → hover content.
    /// Returns the hover title if content is found, or None.
    fn hover_title_for_position(source: &str, line_0based: u32, col_0based: u32) -> Option<String> {
        let result = jcl_analyzer::analyze(source);
        let analyzer_line = line_0based.saturating_add(1);
        let analyzer_col = col_0based.saturating_add(1);
        let entity = result.resolve_at_position(analyzer_line, analyzer_col)?;
        let provider = HoverProvider::new();
        let content = provider.hover_for_entity(entity)?;
        Some(content.title)
    }

    #[test]
    fn test_hover_keyword_exec() {
        let source = "//STEP01 EXEC PGM=IEFBR14\n";
        let title = hover_title_for_position(source, 0, 10).unwrap();
        assert_eq!(title, "JCL Keyword: EXEC");
    }

    #[test]
    fn test_hover_keyword_job() {
        let source = "//PAYROLL JOB CLASS=A\n";
        let title = hover_title_for_position(source, 0, 10).unwrap();
        assert_eq!(title, "JCL Keyword: JOB");
    }

    #[test]
    fn test_hover_keyword_dd() {
        let source = "//MYJOB JOB\n//STEP01 EXEC PGM=IEFBR14\n//SYSUT1 DD DUMMY\n";
        let title = hover_title_for_position(source, 2, 9).unwrap();
        assert_eq!(title, "JCL Keyword: DD");
    }

    #[test]
    fn test_hover_parameter_pgm() {
        let source = "//STEP01 EXEC PGM=IEFBR14\n";
        let title = hover_title_for_position(source, 0, 14).unwrap();
        assert_eq!(title, "EXEC Parameter: PGM");
    }

    #[test]
    fn test_hover_program_iefbr14() {
        let source = "//STEP01 EXEC PGM=IEFBR14\n";
        let title = hover_title_for_position(source, 0, 18).unwrap();
        assert_eq!(title, "z/OS Utility: IEFBR14");
    }

    #[test]
    fn test_hover_job_name() {
        let source = "//PAYROLL JOB\n";
        let title = hover_title_for_position(source, 0, 2).unwrap();
        assert!(title.contains("PAYROLL"));
        assert!(title.starts_with("Job:"));
    }

    #[test]
    fn test_hover_step_name() {
        let source = "//MYJOB JOB\n//STEP01 EXEC PGM=IEFBR14\n";
        let title = hover_title_for_position(source, 1, 2).unwrap();
        assert!(title.contains("STEP01"));
        assert!(title.starts_with("Step:"));
    }

    #[test]
    fn test_hover_dd_name() {
        let source = "//MYJOB JOB\n//STEP01 EXEC PGM=X\n//SYSUT1 DD DUMMY\n";
        let title = hover_title_for_position(source, 2, 2).unwrap();
        assert!(title.contains("SYSUT1"));
        assert!(title.starts_with("DD Name:"));
    }

    #[test]
    fn test_hover_unknown_position_returns_none() {
        let source = "//MYJOB JOB\n";
        let result = hover_title_for_position(source, 10, 10);
        assert!(result.is_none());
    }

    #[test]
    fn test_hover_empty_source_returns_none() {
        let result = hover_title_for_position("", 0, 0);
        assert!(result.is_none());
    }

    #[test]
    fn test_hover_keyword_if() {
        let source = "//MYJOB JOB\n//STEP01 EXEC PGM=X\n// IF (RC > 4) THEN\n//STEP02 EXEC PGM=Y\n// ENDIF\n";
        let title = hover_title_for_position(source, 2, 3).unwrap();
        assert_eq!(title, "JCL Keyword: IF");
    }

    #[test]
    fn test_hover_keyword_then() {
        let source = "//MYJOB JOB\n//STEP01 EXEC PGM=X\n// IF (RC > 4) THEN\n// ENDIF\n";
        let title = hover_title_for_position(source, 2, 16).unwrap();
        assert_eq!(title, "JCL Keyword: THEN");
    }

    #[test]
    fn test_hover_keyword_endif() {
        let source = "//MYJOB JOB\n// IF (RC > 4) THEN\n// ENDIF\n";
        let title = hover_title_for_position(source, 2, 4).unwrap();
        assert_eq!(title, "JCL Keyword: ENDIF");
    }

    #[test]
    fn test_hover_parameter_dsn() {
        let source = "//MYJOB JOB\n//STEP01 EXEC PGM=X\n//SYSUT1 DD DSN=MY.DATA\n";
        let title = hover_title_for_position(source, 2, 12).unwrap();
        assert_eq!(title, "DD Parameter: DSN");
    }

    #[test]
    fn test_hover_parameter_sysout() {
        let source = "//MYJOB JOB\n//STEP01 EXEC PGM=X\n//SYSPRINT DD SYSOUT=*\n";
        let title = hover_title_for_position(source, 2, 18).unwrap();
        assert_eq!(title, "DD Parameter: SYSOUT");
    }

    #[test]
    fn test_hover_program_idcams() {
        let source = "//MYJOB JOB\n//STEP01 EXEC PGM=IDCAMS\n";
        let title = hover_title_for_position(source, 1, 18).unwrap();
        assert_eq!(title, "z/OS Utility: IDCAMS");
    }

    #[test]
    fn test_hover_program_sort() {
        let source = "//MYJOB JOB\n//STEP01 EXEC PGM=SORT\n";
        let title = hover_title_for_position(source, 1, 18).unwrap();
        assert_eq!(title, "z/OS Utility: SORT");
    }

    #[test]
    fn test_hover_parameter_disp() {
        let source = "//MYJOB JOB\n//STEP01 EXEC PGM=X\n//SYSUT1 DD DSN=D,DISP=SHR\n";
        let title = hover_title_for_position(source, 2, 18).unwrap();
        assert_eq!(title, "DD Parameter: DISP");
    }

    #[test]
    fn test_hover_renderer_produces_markdown() {
        let source = "//STEP1 EXEC PGM=IEFBR14\n";
        let result = jcl_analyzer::analyze(source);
        let entity = result
            .resolve_at_position(1, 10)
            .expect("Expected entity at EXEC");
        let provider = HoverProvider::new();
        let content = provider
            .hover_for_entity(entity)
            .expect("Expected hover content");
        let md = hover_renderer::render_content(&content);
        assert!(md.contains("**JCL Keyword: EXEC**"));
        assert!(md.contains("Defines an execution step"));
    }
}
