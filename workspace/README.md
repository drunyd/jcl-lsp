# JCL Language Server

An enterprise-grade Language Server Protocol (LSP) implementation for IBM Job Control Language (JCL), designed to run on both Linux and z/OS USS environments.

## Architecture

```
jcl-lsp (binary)
    └── tower-lsp + tokio (LSP transport over stdio)
    └── jcl-analyzer  (semantic validation, symbol extraction)
    │       └── jcl-common  (Span, Diagnostic types)
    └── jcl-parser    (lexer + recursive-descent parser)
            └── jcl-common
    └── jcl-zos       (platform abstraction, independent)
```

**Pipeline**: `Input → Lexer → Parser → Analyzer → Diagnostics + Symbols`

### Design Philosophy

1. **Minimal platform dependencies**: Core crates (`jcl-parser`, `jcl-analyzer`, `jcl-common`) avoid external dependencies for portability to z/OS USS. Only the `jcl-lsp` crate uses `tower-lsp` for LSP protocol handling.

2. **Clean stage separation**: Lexer tokenizes, parser validates grammar, analyzer checks semantics. Each stage is independently testable.

3. **Stdio-only transport**: No TCP, no filesystem watchers, no platform-specific IPC. Works on any system with stdin/stdout.

4. **Panic-safe**: All parse/analyze operations are wrapped in `catch_unwind`. A parser bug won't crash the editor.

## Neovim Integration

### Prerequisites

- Rust 1.85+ (stable): `rustc --version`
- Neovim 0.9+ (for built-in LSP client)
- Optional: `nvim-lspconfig` plugin for simplified setup

### Build

```bash
# Build the LSP server binary
cargo build -p jcl-lsp --release

# The binary is at: target/release/jcl-lsp
# Add it to your PATH or reference it directly
```

### File Types

The server supports these JCL-related file extensions:

| Extension | Purpose |
|-----------|---------|
| `.jcl`    | Main JCL jobs and job streams |
| `.cntl`   | Control cards, procedures, INCLUDE members |
| `.proc`   | Cataloged procedures |

Neovim needs to recognize these as JCL files. Add this to your config:

```lua
-- Associate file extensions with the 'jcl' filetype
vim.filetype.add({
    extension = {
        jcl = 'jcl',
        cntl = 'jcl',
        proc = 'jcl',
    },
})
```

### Configuration Snippets

#### Minimal `init.lua` (built-in LSP client)

```lua
-- Filetype detection for JCL files
vim.filetype.add({
    extension = {
        jcl = 'jcl',
        cntl = 'jcl',
        proc = 'jcl',
    },
})

-- Configure and launch the JCL LSP server
vim.api.nvim_create_autocmd('FileType', {
    pattern = 'jcl',
    callback = function(args)
        vim.lsp.start({
            name = 'jcl-lsp',
            cmd = { 'jcl-lsp' },              -- binary must be in $PATH
            -- cmd = { '/path/to/jcl-lsp' },   -- or use absolute path
            root_dir = vim.fn.getcwd(),
        })
    end,
})

-- Optional: keymaps for when the LSP attaches
vim.api.nvim_create_autocmd('LspAttach', {
    group = vim.api.nvim_create_augroup('JclLspConfig', {}),
    callback = function(args)
        if vim.bo[args.buf].filetype ~= 'jcl' then return end
        -- Show diagnostic in a floating window
        vim.keymap.set('n', 'K', vim.diagnostic.open_float, { buffer = args.buf })
    end,
})
```

#### With `nvim-lspconfig`

If you use [nvim-lspconfig](https://github.com/neovim/nvim-lspconfig), there
is no built-in config for jcl-lsp yet, but you can create a custom one:

```lua
-- Create a custom lspconfig entry for jcl-lsp
local lspconfig = require('lspconfig')

lspconfig.jcl_lsp = {
    default_config = {
        name = 'jcl-lsp',
        cmd = { 'jcl-lsp' },
        filetypes = { 'jcl' },
        root_dir = lspconfig.util.root_pattern('.git', '.'),
        single_file_support = true,
        settings = {},
    },
}

lspconfig.jcl_lsp.setup({})
```

#### With `lazy.nvim`

```lua
-- In your lazy.nvim plugin spec:
{
    'neovim/nvim-lspconfig',
    config = function()
        local lspconfig = require('lspconfig')

        -- Custom jcl-lsp server config
        lspconfig.jcl_lsp = {
            default_config = {
                name = 'jcl-lsp',
                cmd = { 'jcl-lsp' },
                filetypes = { 'jcl' },
                root_dir = lspconfig.util.root_pattern('.git', '.'),
                single_file_support = true,
                settings = {},
            },
        }

        -- Filetype detection
        vim.filetype.add({
            extension = {
                jcl = 'jcl',
                cntl = 'jcl',
                proc = 'jcl',
            },
        })

        -- Setup the server
        lspconfig.jcl_lsp.setup({})

        -- Optional: configure diagnostic display
        vim.diagnostic.config({
            virtual_text = true,
            signs = true,
            underline = true,
            update_in_insert = false,
            severity_sort = true,
        })
    end,
}
```

### Logging

The server logs to stderr. Control verbosity via `RUST_LOG`:

```bash
# Normal operations (default)
RUST_LOG=jcl_lsp=info jcl-lsp

# Debug-level logging (shows file opens, timings)
RUST_LOG=jcl_lsp=debug jcl-lsp

# Only warnings and errors
RUST_LOG=jcl_lsp=warn jcl-lsp

# Everything (including tower-lsp internals)
RUST_LOG=debug jcl-lsp
```

## Smoke Test

Verify the server works end-to-end:

### 1. Start the server

```bash
# Terminal 1: launch the server with debug logging
cd /path/to/jcllsp
cargo run -p jcl-lsp --release
```

The server waits for LSP input on stdin. You'll see:
```
INFO jcl_lsp: Starting JCL LSP server name=jcl-lsp version=0.1.0 transport=stdio
```

### 2. Open Neovim with test data

```bash
# Terminal 2: open a malformed JCL file
RUST_LOG=jcl_lsp=debug nvim testdata/malformed.jcl
```

### 3. Observe diagnostics

With the Neovim config above, the editor will:

1. Detect `.jcl` filetype
2. Launch `jcl-lsp` as the language server
3. Receive diagnostics for the file

You should see diagnostics for:
- Duplicate JOB statement (error, source: jcl-semantic)
- Malformed EXEC (warning, source: jcl-semantic)
- Duplicate DD name (error, source: jcl-semantic)
- Duplicate SET variable (warning, source: jcl-semantic)

### 4. Edit and observe

```bash
# Still in Neovim, try editing the malformed file:
# - Delete one of the duplicate JOB lines
# - Add PGM= to the EXEC
# - Watch diagnostics update in real-time
```

### 5. Manual test (without Neovim)

You can also test the server directly by piping LSP messages:

```bash
# Initialize the server
printf 'Content-Length: %d\r\n\r\n%s' \
    $(echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}' | wc -c) \
    '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}' \
    | cargo run -p jcl-lsp 2>/dev/null
```

## Test Data

The `testdata/` directory contains sample JCL files for testing:

| File | Description |
|------|-------------|
| `valid.jcl` | Complete job with steps, DDs, and comments |
| `valid.cntl` | Inline procedure (CNTL member) |
| `valid.proc` | PROC statement with parameters |
| `malformed.jcl` | Multiple semantic errors (duplicate JOB, DD, SET) |
| `malformed-execcmd.jcl` | EXEC statements without PGM/PROC |
| `continuation.jcl` | Continuation lines across multiple lines |
| `minimal.jcl` | Minimal valid job structure |

## Developing

### Prerequisites

- Rust 1.85+ (stable)
- `cargo` build tool

### Commands

```bash
# Build all crates
cargo build

# Run all tests (including documentation tests)
cargo test --all

# Run linting
cargo clippy

# Format code
cargo fmt

# Run the LSP server locally
cargo run -p jcl-lsp

# Build release binary
cargo build -p jcl-lsp --release
```

### LSP Test Workflow

```bash
# Terminal 1: build and run the server
cargo build -p jcl-lsp && cargo run -p jcl-lsp

# Terminal 2: edit a JCL file with Neovim
RUST_LOG=jcl_lsp=debug nvim testdata/valid.jcl

# Try adding errors and watch diagnostics update
# The server logs (stderr) show timing and diagnostic counts
```

## Server Diagnostics

Diagnostics include a `source` field to distinguish origin:

| Source | Stage | Description |
|--------|-------|-------------|
| `jcl-syntax` | Parser | Lexical errors (unclosed strings), syntax errors (unexpected tokens) |
| `jcl-semantic` | Analyzer | Semantic issues (duplicate JOB, malformed EXEC, duplicate DD/SET) |
| `jcl-internal` | Runtime | Internal errors (parser panics caught by panic guard) |

## What's NOT Implemented Yet

These features are planned for future releases:

- Completion (symbolic variable, dataset name proposals)
- Hover documentation (JCL keyword reference)
- Semantic tokens (syntax highlighting)
- Go-to-definition / references
- Workspace-level indexing
- INCLUDE resolution
- PROC expansion
- Dataset existence checks
- JES-specific validation
- RACF integration

## z/OS USS Portability Goals

The architecture prioritizes cross-platform compatibility:

1. **No libc or Unix-specific dependencies**: All platform abstractions are explicit traits in `jcl-zos`
2. **EBCDIC consideration**: JCL originates on EBCDIC systems; future text handling will need encoding translation
3. **USS compatibility**: Core crates target portable Rust, avoiding platform-specific APIs
4. **Transport flexibility**: Stdio transport works on USS; no Linux-specific IPC

## License

MIT OR Apache-2.0
