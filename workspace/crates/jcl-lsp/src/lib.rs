//! JCL Language Server Protocol implementation.
//!
//! ## Architecture
//!
//! This crate implements a minimal LSP server using tower-lsp over stdio.
//! The design intentionally keeps the LSP layer thin, delegating to specialized
//! crates for parsing and analysis.
//!
//! ```text
//! stdin → tower-lsp (stdio transport) → Backend → jcl-parser
//!              ↓                              ↓
//! stdout ← JSON-RPC Response ←──── diagnostics
//! ```
//!
//! ## Why stdio Transport?
//!
//! Stdio (stdin/stdout) is the preferred transport for several reasons:
//!
//! 1. **Universal Compatibility**: Works on any platform with standard I/O,
//!    including z/OS USS which supports stdin/stdout redirection.
//!
//! 2. **Process Isolation**: Each editor session spawns a separate LSP process,
//!    avoiding shared state issues and allowing easy restart.
//!
//! 3. **Firewall-Friendly**: No need to open network ports, which may be
//!    restricted in enterprise environments.
//!
//! 4. **Simplicity**: No TLS, certificates, or network configuration needed.
//!
//! ## z/OS USS Portability
//!
//! The stdio transport is essential for z/OS USS deployment:
//! - USS processes can communicate via stdin/stdout pipes
//! - No dependence on POSIX sockets (which have limitations on USS)
//! - Neovim and other editors on USS can use the same integration
//!
//! ## Layer Separation
//!
//! - **jcl-lsp**: LSP protocol handling, document management, diagnostic publishing
//! - **jcl-parser**: JCL syntax parsing and diagnostics
//! - **jcl-analyzer**: Semantic analysis (future)
//!
//! This separation ensures parser changes don't require LSP modifications
//! and enables testing parsing independently.

pub use tower_lsp::{Client, LspService, ClientSocket};
use tracing::info;

mod backend;
mod completion;
mod hover_renderer;
mod semantic_tokens;

pub use backend::Backend;

/// Creates a new LSP service with the JCL backend.
///
/// This function wires together the tower-lsp service with our backend,
/// enabling stdio transport and diagnostic publishing.
pub fn create_service() -> (LspService<Backend>, ClientSocket) {
    info!("Creating JCL LSP service");

    LspService::new(Backend::new)
}