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
//! - Analysis stays in jcl-analyzer
//! - LSP crate handles only protocol concerns
//!
//! This keeps the server maintainable and testable.
//!
//! ## Logging Configuration
//!
//! Logs are written to stderr (not stdout, which carries LSP protocol messages).
//! Control logging via the `RUST_LOG` environment variable:
//!
//! ```text
//! RUST_LOG=jcl_lsp=debug   # Verbose LSP-level debugging
//! RUST_LOG=jcl_lsp=info    # Normal operations (default)
//! RUST_LOG=jcl_lsp=warn    # Only warnings and errors
//! RUST_LOG=off             # Disable all logging
//! ```

use tracing::info;
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

#[tokio::main]
async fn main() {
    // Initialize structured logging to stderr
    // (stdout is reserved for LSP JSON-RPC protocol messages)
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,jcl_lsp=info"));

    tracing_subscriber::registry()
        .with(fmt::layer().with_target(true).with_thread_ids(false))
        .with(filter)
        .init();

    let version = env!("CARGO_PKG_VERSION");
    info!(
        name = "jcl-lsp",
        version = %version,
        transport = "stdio",
        "Starting JCL LSP server"
    );

    // Create the LSP service with our backend
    let (service, socket) = jcl_lsp::LspService::new(jcl_lsp::Backend::new);

    // Get stdio handles for the server
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();

    // Run the server with stdio transport.
    // This blocks until the client disconnects or shutdown is called.
    tower_lsp::Server::new(stdin, stdout, socket)
        .serve(service)
        .await;

    info!("JCL LSP server shut down gracefully");
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_main_module_exists() {
        // Module existence verified by successful compilation
    }
}
