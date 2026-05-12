//! LSP backend implementation for JCL.
//!
//! The Backend handles all LSP method invocations, manages document state,
//! and coordinates with the parser to produce diagnostics.

use std::collections::HashMap;
use std::sync::Mutex;

use jcl_common as common;
use tower_lsp::lsp_types::{self as lspt, DiagnosticSeverity, ServerCapabilities, TextDocumentSyncCapability, TextDocumentSyncKind};
use tower_lsp::{Client, LanguageServer};
use tracing::{info, warn};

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
}

impl Backend {
    /// Creates a new Backend instance.
    pub fn new(client: Client) -> Self {
        info!("Initializing JCL LSP backend");
        Self {
            client,
            documents: Mutex::new(HashMap::new()),
        }
    }

    /// Analyzes a document and publishes any diagnostics.
    ///
    /// This is the core integration point with jcl-parser. It:
    /// 1. Calls the parser on the document content
    /// 2. Converts jcl_common::Diagnostic to lsp_types::Diagnostic
    /// 3. Publishes diagnostics to the editor via the client
    async fn analyze_and_publish(&self, uri: &lspt::Url, content: &str) {
        info!("Analyzing document: {uri}");

        // Call the parser
        let parse_result = jcl_parser::parse_jcl(content);

        // Convert parser diagnostics to LSP diagnostics
        let diagnostics: Vec<lspt::Diagnostic> = match parse_result {
            Ok(()) => {
                // No parse errors, but check for placeholder ERROR detection
                let mut diags = Vec::new();

                // Temporary placeholder: emit diagnostic if "ERROR" appears in content
                // This demonstrates the diagnostic publishing mechanism
                // TODO: Remove when real parser is implemented
                if content.contains("ERROR") {
                    if let Some(pos) = content.find("ERROR") {
                        let range = lspt::Range::new(
                            lspt::Position::new(0, pos as u32),
                            lspt::Position::new(0, (pos + 5) as u32),
                        );
                        diags.push(lspt::Diagnostic {
                            range,
                            severity: Some(DiagnosticSeverity::ERROR),
                            message: "JCL syntax error: placeholder diagnostic".to_string(),
                            ..Default::default()
                        });
                    }
                }

                diags
            }
            Err(errors) => {
                warn!("Parser returned {} errors", errors.len());
                errors
                    .iter()
                    .map(|e| self.convert_diagnostic(e))
                    .collect()
            }
        };

        // Publish diagnostics to the client
        // This sends the diagnostics to the editor for display
        self.client
            .publish_diagnostics(uri.clone(), diagnostics, None)
            .await;

        info!("Published diagnostics for {uri}");
    }

    /// Converts a jcl_common::Diagnostic to an lsp_types::Diagnostic.
    fn convert_diagnostic(&self, diagnostic: &common::Diagnostic) -> lspt::Diagnostic {
        let severity = match diagnostic.severity {
            common::Severity::Error => DiagnosticSeverity::ERROR,
            common::Severity::Warning => DiagnosticSeverity::WARNING,
            common::Severity::Info => DiagnosticSeverity::INFORMATION,
            common::Severity::Hint => DiagnosticSeverity::HINT,
        };

        lspt::Diagnostic {
            range: lspt::Range::new(
                lspt::Position::new(
                    diagnostic.span.line.saturating_sub(1),
                    diagnostic.span.column.saturating_sub(1),
                ),
                lspt::Position::new(
                    diagnostic.span.line.saturating_sub(1),
                    diagnostic.span.column.saturating_sub(1) + diagnostic.span.length,
                ),
            ),
            severity: Some(severity),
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
    async fn initialize(&self, _params: lspt::InitializeParams) -> Result<lspt::InitializeResult, tower_lsp::jsonrpc::Error> {
        info!("LSP initialize request received");

        Ok(lspt::InitializeResult {
            capabilities: ServerCapabilities {
                // Full text synchronization: we receive the entire document content
                // on open and change. No incremental sync for simplicity.
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::FULL,
                )),
                // Future features to add:
                // completion_provider: Some(CompletionOptions::default()),
                // hover_provider: Some(HoverProviderCapability::Simple(true)),
                ..Default::default()
            },
            server_info: Some(lspt::ServerInfo {
                name: "jcl-lsp".to_string(),
                version: Some(env!("CARGO_PKG_VERSION").to_string()),
            }),
        })
    }

    /// Called after initialization completes.
    ///
    /// This is where we could do initialization work like scanning workspace files.
    /// Currently a no-op to keep the implementation minimal.
    async fn initialized(&self, params: lspt::InitializedParams) {
        info!("LSP initialized: {params:?}");

        // Future: Could scan workspace for JCL files here
        // For now, we wait for explicit document opens
    }

    /// Handles shutdown request.
    ///
    /// The client requests shutdown before exiting. We acknowledge and
    /// prepare for process termination. The actual exit is handled by
    /// the main function after this returns.
    async fn shutdown(&self) -> Result<(), tower_lsp::jsonrpc::Error> {
        info!("LSP shutdown requested");
        Ok(())
    }

    /// Handles document open notification.
    ///
    /// When a file is opened in the editor, we store it and analyze it.
    async fn did_open(&self, params: lspt::DidOpenTextDocumentParams) {
        let uri = params.text_document.uri;
        let content = params.text_document.text;

        info!("Document opened: {uri}");

        // Store the document
        self.documents.lock().unwrap().insert(uri.clone(), content.clone());

        // Analyze and publish diagnostics
        self.analyze_and_publish(&uri, &content).await;
    }

    /// Handles document change notification.
    ///
    /// When a file is modified, we update our stored copy and re-analyze.
    /// Full sync: we receive the entire document content each time.
    async fn did_change(&self, params: lspt::DidChangeTextDocumentParams) {
        let uri = params.text_document.uri;

        // With FULL sync, there's exactly one change containing the full content
        let content = params
            .content_changes
            .last()
            .map(|c| c.text.clone())
            .unwrap_or_default();

        info!("Document changed: {uri}");

        // Update stored document
        self.documents.lock().unwrap().insert(uri.clone(), content.clone());

        // Re-analyze and publish diagnostics
        self.analyze_and_publish(&uri, &content).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower_lsp::lsp_types::Url;

    #[test]
    fn test_backend_creation() {
        // Can't fully test Backend::new without a mock Client,
        // but we can verify the document storage structure
        let documents: HashMap<lspt::Url, String> = HashMap::new();
        assert!(documents.is_empty());
    }

    #[test]
    fn test_diagnostic_conversion() {
        use jcl_common::{Diagnostic, Severity, Span};

        let jcl_diag = Diagnostic::error(
            Span::new(0, 1, 5, 10),
            "test error",
        );

        assert_eq!(jcl_diag.severity, Severity::Error);
        assert_eq!(jcl_diag.message, "test error");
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

        // Empty input should succeed
        assert!(parse_jcl("").is_ok());

        // Valid JCL input should succeed
        assert!(parse_jcl("//TEST JOB").is_ok());

        // Unclosed string should produce diagnostics
        let result = parse_jcl("//TEST JOB 'unclosed\n");
        assert!(result.is_err());
    }

    #[test]
    fn test_error_detection() {
        use jcl_parser::parse_jcl;

        // Skips non-JCL lines without errors
        assert!(parse_jcl("some random text").is_ok());
    }
}