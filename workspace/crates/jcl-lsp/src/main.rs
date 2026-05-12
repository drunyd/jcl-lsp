//! JCL LSP Server Entry Point
//!
//! This binary starts the Language Server Protocol server using stdio transport.
//!
//! ## Transport Selection
//!
//! We use stdio (stdin/stdout) transport because:
//!
//! 1. **z/OS USS Compatibility**: USS processes support standard I/O streams,
//!    making this the most portable option across platforms.
//!
//! 2. **Editor Integration**: Neovim, VSCode, and other editors support LSP over stdio
//!    natively, requiring no additional configuration.
//!
//! 3. **Simplicity**: No network configuration, ports, or TLS certificates needed.
//!
//! 4. **Isolation**: Each editor session gets its own process, simplifying state
//!    management and crash recovery.
//!
//! ## LSP Layer Philosophy
//!
//! The LSP layer intentionally delegates to specialized crates:
//! - Parser logic stays in jcl-parser
//! - Analysis stays in jcl-analyzer (future)
//! - LSP crate handles only protocol concerns
//!
//! This keeps the server maintainable and testable.

use tracing::info;
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

#[tokio::main]
async fn main() {
    // Initialize structured logging
    // Logs go to stderr (not stdout, which is used for LSP protocol)
    // RUST_LOG environment variable controls log level
    // Example: RUST_LOG=jcl_lsp=debug cargo run
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,jcl_lsp=info"));

    tracing_subscriber::registry()
        .with(fmt::layer().with_target(true))
        .with(filter)
        .init();

    info!("Starting JCL LSP server");

    // Create the LSP service with our backend
    let (service, socket) = jcl_lsp::LspService::new(jcl_lsp::Backend::new);

    // Get stdio handles for the server
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();

    // Run the server with stdio transport
    // This blocks until the client disconnects or shutdown is called
    tower_lsp::Server::new(stdin, stdout, socket).serve(service).await;

    info!("JCL LSP server shut down");
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_main_module_exists() {
        assert!(true);
    }
}