# JCL Language Server

An enterprise-grade Language Server Protocol (LSP) implementation for IBM Job Control Language (JCL), designed to run on both Linux and z/OS USS environments.

## Architecture

```
jcl-lsp (binary)
    └── tower-lsp + tokio (LSP transport over stdio)
    │   └── completion     (keyword/proposal + symbol-based)
    │   └── hover          (entity → markdown rendering)
    │   └── semantic_tokens (AST-driven highlighting)
    └── jcl-analyzer  (semantic validation, symbol extraction, entity model)
    │       └── jcl-common  (Span, Diagnostic types)
    │       └── entity      (SemanticEntity: JobName, StepName, DdName, ...)
    │       └── hover       (HoverProvider, HoverContent — no LSP types)
    └── jcl-parser    (lexer + recursive-descent parser)
    │       └── ast         (JOB, EXEC, DD, SET, PROC, PEND, IF/THEN/ELSE/ENDIF, comments, continuations)
    │       └── jcl-common
    └── jcl-zos       (trait-based platform abstraction)
```

**Pipeline**: `Input → Lexer → Parser → Analyzer → Diagnostics + Symbols + SemanticEntities`

### Design Philosophy

1. **Minimal platform dependencies**: Core crates (`jcl-parser`, `jcl-analyzer`, `jcl-common`) avoid external dependencies for portability to z/OS USS. Only the `jcl-lsp` crate uses `tower-lsp` for LSP protocol handling.

2. **Clean stage separation**: Lexer tokenizes, parser validates grammar, analyzer checks semantics. Each stage is independently testable.

3. **Stdio-only transport**: No TCP, no filesystem watchers, no platform-specific IPC. Works on any system with stdin/stdout.

4. **Panic-safe**: All parse/analyze operations are wrapped in `catch_unwind`. A parser bug won't crash the editor.

5. **AST-driven code intelligence**: Semantic tokens, completion, and hover content derive from parsed AST structures — not regex or heuristics.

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

Verify the server works end-to-end without an editor:

```bash
# Build and launch the server
cargo run -p jcl-lsp --release 2>/tmp/jcl-lsp.log &
sleep 1

# Send an LSP initialize request
printf 'Content-Length: %d\r\n\r\n%s' \
    $(echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}' | wc -c) \
    '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}' \
    | cargo run -p jcl-lsp 2>/dev/null

# With Neovim:
RUST_LOG=jcl_lsp=debug nvim -c "set ft=jcl" anyfile.jcl
```

The server logs to stderr (visible in the terminal that launched it, or check `/tmp/jcl-lsp.log`).

## Testing

All tests are unit tests co-located with their respective crates:

```bash
# Run all tests
cargo test --all

# Run specific crate tests
cargo test -p jcl-parser
cargo test -p jcl-analyzer
cargo test -p jcl-lsp
cargo test -p jcl-common
```

Test coverage includes:
- Valid JCL parsing and analysis
- Malformed input recovery
- Continuation line handling
- IF/THEN/ELSE/ENDIF blocks
- Duplicate JOB, DD, SET detection
- Semantic entity resolution (hover, navigation)
- Completion context detection and prefix filtering
- Semantic token accuracy and delta encoding
- Hover content for all documented keywords, parameters, and programs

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

# Terminal 2: open any JCL file with Neovim
RUST_LOG=jcl_lsp=debug nvim myjob.jcl

# Try adding errors and watch diagnostics update
# The server logs (stderr) show timing and diagnostic counts
# Test features: hover over keywords, invoke completion, observe semantic highlighting
```

## Server Capabilities

| Feature | Status | Description |
|---------|--------|-------------|
| Diagnostics | ✅ | Syntax + semantic errors/warnings with source tracking |
| Completion | ✅ | Context-aware: statement keywords, EXEC/DD/JOB params, symbol references |
| Hover | ✅ | Entity-aware docs for keywords, parameters, programs, names |
| Semantic tokens | ✅ | AST-driven highlighting (keyword, namespace, function, variable, property, etc.) |
| IF/THEN/ELSE/ENDIF | ✅ | Full structural parsing, analysis, highlighting |
| Go-to-definition | ❌ | Planned |
| References | ❌ | Planned |
| Rename | ❌ | Planned |
| Workspace symbols | ❌ | Planned |
| INCLUDE resolution | ❌ | Future |
| PROC expansion | ❌ | Future |
| Dataset validation | ❌ | Future (via jcl-zos) |
| JES/RACF integration | ❌ | Future (via jcl-zos) |

## Diagnostics Sources

Diagnostics include a `source` field to distinguish origin:

| Source | Stage | Description |
|--------|-------|-------------|
| `jcl` | Parser | Default source for general parse issues |
| `jcl-semantic` | Analyzer | Semantic issues (duplicate JOB, malformed EXEC, duplicate DD/SET) |
| `jcl-internal` | Runtime | Internal errors (parser panics caught by panic guard) |

## z/OS USS Portability Goals

The architecture prioritizes cross-platform compatibility:

1. **No libc or Unix-specific dependencies**: All platform abstractions are explicit traits in `jcl-zos`
2. **EBCDIC consideration**: JCL originates on EBCDIC systems; future text handling will need encoding translation
3. **USS compatibility**: Core crates target portable Rust, avoiding platform-specific APIs
4. **Transport flexibility**: Stdio transport works on USS; no Linux-specific IPC

## License

MIT OR Apache-2.0
