# JCL Language Server

An enterprise-grade Language Server Protocol (LSP) implementation for IBM Job Control Language (JCL), designed to run on both Linux and z/OS USS environments.

## Architecture

The project is organized as a Rust workspace with layered crates that separate concerns:

```
jcl-lsp (binary)
    └── jcl-analyzer
            └── jcl-common
    └── jcl-parser
            └── jcl-common
    └── jcl-zos (independent)
```

### Design Philosophy

1. **No runtime dependencies**: This codebase avoids async runtimes (tokio, async-std) and platform-specific crates to ensure portability to z/OS USS.

2. **Layered architecture**: Core data structures are in `jcl-common`, with parsing and analysis building on top.

3. **Dependency isolation**: `jcl-zos` is independent from other crates, allowing it to be extended with z/OS-specific functionality without coupling to the LSP layer.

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

## z/OS USS Portability Goals

The architecture prioritizes cross-platform compatibility:

1. **No libc or Unix-specific dependencies**: All platform abstractions are explicit traits
2. **Standard library only**: Uses `std` exclusively, no external async runtimes
3. **EBCDIC consideration**: JCL originates on EBCDIC systems; text handling will need care
4. **USS compatibility**: Code compiles for `*-ibm-none-elf` target (z/OS USS)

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
```

## License

MIT OR Apache-2.0
