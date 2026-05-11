//! JCL Language Server Protocol implementation.
//!
//! This binary crate implements the LSP over stdio (JSON-RPC).
//! It coordinates parsing, analysis, and diagnostics to provide
//! language server functionality for JCL.
//!
//! ## LSP Communication
//!
//! The server communicates via JSON-RPC over stdin/stdout:
//! - Reads requests from stdin
//! - Writes responses/errors to stdout
//!
//! ## Architecture
//!
//! ```text
//! stdin → JSON-RPC Router → Handler → (Parser/Analyzer)
//!                              ↓
//! stdout ← JSON-RPC Response
//! ```
//!
//! ## Future Enhancements
//!
//! - Full LSP endpoint implementation
//! - Incremental document synchronization
//! - Symbol workspace queries
//! - Code completion
//! - Hover documentation

fn main() {
    println!("JCL LSP starting");
}