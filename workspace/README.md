# JCL Language Server

An enterprise-grade Language Server Protocol (LSP) implementation for IBM Job Control Language (JCL), designed to run on both Linux and z/OS USS environments.

## Architecture

The project is organized as a Rust workspace with layered crates that separate concerns:

```
jcl-lsp (binary)
    └── tower-lsp + tokio (LSP transport)
    └── jcl-analyzer
            └── jcl-common
    └── jcl-parser
            └── jcl-common
    └── jcl-zos (independent)
```

### Design Philosophy

1. **Minimal platform dependencies**: The `jcl-parser`, `jcl-analyzer`, and `jcl-common` crates avoid external dependencies for portability. The `jcl-lsp` crate uses tower-lsp for LSP protocol handling.

2. **Layered architecture**: Core data structures are in `jcl-common`, with parsing and analysis building on top.

3. **Dependency isolation**: `jcl-zos` is independent from other crates, allowing it to be extended with z/OS-specific functionality without coupling to the LSP layer.

4. **Thin LSP layer**: The `jcl-lsp` crate handles only protocol concerns, delegating parsing to `jcl-parser` and future analysis to `jcl-analyzer`.

## Crate Responsibilities

### `jcl-common`
Foundation crate containing core types shared across all other crates:
- `Span`: Source location tracking (file, line, column, length)
- `Diagnostic`: Error/warning/hint reporting structures
- These types are used by parser, analyzer, and LSP components

### `jcl-parser`
JCL syntax parsing:
- Tokenizes JCL source code
- Produces parse trees or ASTs
- Generates diagnostics for syntax errors
- Currently minimal: `parse_jcl()` returns diagnostics

### `jcl-analyzer`
Semantic analysis of JCL:
- Type checking
- Symbol resolution
- Semantic validation
- Future: cross-reference analysis, data flow

### `jcl-zos`
Abstraction layer for z/OS-specific functionality:
- `ZosEnvironment` trait: defines interface for z/OS operations
- Allows runtime injection of platform-specific implementations
- No direct z/OS dependencies - pure Rust abstractions

### `jcl-lsp`
Language Server Protocol implementation:
- Implements LSP server over stdio (JSON-RPC)
- Coordinates parsing, analysis, and diagnostics
- Handles LSP requests: textDocument/*, workspace/*

## Running the LSP Server

### Prerequisites

- Rust 1.85+ (stable)
- `cargo` build tool

### Build and Run

```bash
# Build the LSP server
cargo build -p jcl-lsp

# Run the server (waits for LSP protocol input)
cargo run -p jcl-lsp
```

### Environment Variables

- `RUST_LOG`: Controls logging level
  - Example: `RUST_LOG=jcl_lsp=debug cargo run -p jcl-lsp`
  - Default: `info`

### Protocol Transport

The server uses **stdio (stdin/stdout)** for LSP communication. This is essential for:

1. **z/OS USS Compatibility**: USS processes support standard I/O streams, making stdio the most portable option across platforms.

2. **Editor Integration**: Neovim, VSCode (via extension), and other editors support LSP over stdio natively.

3. **Process Isolation**: Each editor session spawns a separate LSP process, simplifying state management and crash recovery.

4. **Firewall-Friendliness**: No network ports required, avoiding enterprise network restrictions.

5. **Simplicity**: No TLS, certificates, or network configuration needed.

## Neovim Integration

To use the JCL LSP server with Neovim, add this to your Neovim configuration:

```lua
-- In your init.lua or using lazy.nvim/plug/etc.

-- Using nvim-lspconfig (recommended)
local lspconfig = require('lspconfig')

lspconfig.jcl_lsp.setup({
    cmd = {'path/to/jcl-lsp'},  -- Path to the built binary
    filetypes = {'jcl'},
    root_dir = lspconfig.util.root_pattern('*.jcl', '.jcl-lsp'),
    settings = {
        jcl = {
            -- Future configuration options
        }
    }
})
```

With `nvim-lspconfig`, if the binary is in your `$PATH`, you can simply use:

```lua
lspconfig.jcl_lsp.setup({})
```

### Manual Testing

You can test the LSP server manually by sending JSON-RPC messages:

```bash
# Start the server
cargo run -p jcl-lsp

# In another terminal, send test messages via named pipe or stdin
```

## z/OS USS Portability Goals

The architecture prioritizes cross-platform compatibility:

1. **No libc or Unix-specific dependencies**: All platform abstractions are explicit traits in `jcl-zos`

2. **EBCDIC consideration**: JCL originates on EBCDIC systems; future text handling will need encoding translation

3. **USS compatibility**: Core crates target portable Rust, avoiding platform-specific APIs

4. **Transport flexibility**: Stdio transport works on USS; future TCP transport could be added as an option

### Future Considerations

- Character encoding handling (ASCII/EBCDIC translation)
- Dataset path handling (HLQ, partitioned datasets)
- z/OS Unix file system integration
- SMF record access for job analysis

## Building

```bash
# Build all crates
cargo build

# Run tests
cargo test

# Run clippy
cargo clippy

# Format code
cargo fmt
```

## Testing

```bash
# Run all tests including documentation tests
cargo test --all

# Run with output
cargo test --all -- --nocapture

# Run specific crate tests
cargo test -p jcl-parser
cargo test -p jcl-lsp
```

## License

MIT OR Apache-2.0