# JCL LSP Architecture

## Overview

This project implements a Language Server Protocol (LSP) server for IBM JCL (Job Control Language).

Primary goals:

* enterprise-grade JCL understanding
* portability to z/OS USS
* clean compiler-style architecture
* editor-agnostic design
* maintainability over time
* semantic correctness over heuristics

The implementation is intentionally structured like a compiler frontend rather than a typical editor plugin.

---

# Core Design Principles

## 1. Strict Layer Separation

The project intentionally separates:

* lexical analysis
* parsing
* semantic analysis
* transport/LSP protocol
* z/OS integration

These layers must remain independent.

### Important Rule

Semantic logic must NEVER leak into:

* lexer
* parser
* transport layer

Likewise:

* LSP concepts must NEVER leak into parser/analyzer layers.

---

## 2. Thin LSP Layer

The `jcl-lsp` crate is intentionally thin.

Responsibilities:

* LSP transport
* request routing
* diagnostics publishing
* completion forwarding
* semantic token forwarding

Non-responsibilities:

* parsing
* semantic validation
* JCL business logic

The LSP server should primarily orchestrate existing compiler components.

---

## 3. Portability First

A primary project goal is eventual support for:

* z/OS USS
* Open Enterprise Foundation environments
* terminal-first workflows
* remote editing workflows

Therefore the project avoids:

* Linux-specific APIs
* epoll-specific assumptions
* GUI assumptions
* filesystem watchers
* platform-specific IPC
* mmap dependencies

Preferred:

* stdio transport
* portable filesystem APIs
* deterministic processing

---

## 4. Deterministic Behavior

The language server should prioritize:

* correctness
* predictability
* stability
* debuggability

over:

* fuzzy heuristics
* AI-like behavior
* implicit guessing

Enterprise JCL tooling must behave consistently.

---

# Workspace Structure

```text
crates/
  jcl-common/
  jcl-parser/
  jcl-analyzer/
  jcl-lsp/
  jcl-zos/
```

---

# Crate Responsibilities

## jcl-common

Shared foundational types.

Contains:

* Span
* Diagnostic
* Severity
* shared utility types

Must remain lightweight.

Should NOT depend on:

* LSP
* parser
* analyzer
* z/OS integration

---

## jcl-parser

Responsible for:

* lexing
* tokenization
* AST construction
* syntax diagnostics

Contains:

* lexer
* parser
* AST structures
* parser recovery logic

Must NOT contain:

* semantic validation
* filesystem access
* z/OS access
* LSP logic

### Parsing Strategy

Preferred:

* handwritten recursive descent parser

Avoid:

* parser generators
* macro-heavy parser frameworks

Reason:
JCL contains contextual and continuation-sensitive syntax that is easier to maintain with explicit parsing logic.

---

## jcl-analyzer

Responsible for:

* semantic validation
* symbol extraction
* semantic diagnostics
* statement relationship analysis

Consumes:

* AST from jcl-parser

Produces:

* semantic diagnostics
* symbols
* semantic model information

Must remain:

* deterministic
* side-effect free
* reusable outside the LSP

Must NOT:

* access filesystem
* access datasets
* call z/OS APIs
* contain transport logic

Future enterprise features:

* PROC resolution
* INCLUDE expansion
* symbolic substitution
* JES-aware validation

should be implemented here or in adjacent semantic layers.

---

## jcl-lsp

Responsible for:

* stdio transport
* tower-lsp integration
* request handling
* diagnostics publishing
* completion integration
* semantic token integration

The LSP layer should:

* delegate parsing
* delegate semantic analysis
* remain transport-focused

Must NOT:

* duplicate parser logic
* duplicate analyzer logic
* contain semantic rules

---

## jcl-zos

Reserved for:

* z/OS USS integration
* dataset access
* JES interaction
* catalog lookup
* RACF-aware validation
* enterprise integration

This crate isolates platform-specific behavior from the portable compiler core.

This separation is critical.

The parser/analyzer should remain usable:

* on Linux
* in CI pipelines
* in offline tooling
* in tests

without requiring z/OS connectivity.

---

# Processing Pipeline

The intended architecture:

```text
Source Text
    ↓
Lexer
    ↓
Tokens
    ↓
Parser
    ↓
AST
    ↓
Semantic Analyzer
    ↓
Symbols + Diagnostics
    ↓
LSP Layer
    ↓
Editor
```

Each stage should have:

* explicit inputs
* explicit outputs
* minimal side effects

---

# Diagnostics Model

Diagnostics are divided into:

## Syntax Diagnostics

Produced by:

* lexer
* parser

Examples:

* malformed statements
* unterminated strings
* unexpected tokens

---

## Semantic Diagnostics

Produced by:

* analyzer

Examples:

* duplicate DD names
* invalid EXEC structure
* duplicate JOB cards

This separation must remain explicit.

---

# Completion Architecture

Completion must be:

* AST-aware
* semantic-aware
* context-aware

Avoid:

* regex-only completion
* line-only heuristics

Completion should use:

* parser context
* semantic symbols
* statement context

---

# Semantic Tokens

Semantic highlighting must be generated from:

* AST
* semantic symbols
* analyzer output

NOT regex matching.

Traditional Vim syntax highlighting remains valuable and is intentionally separate from semantic tokens.

---

# Testing Philosophy

All compiler layers should have:

* unit tests
* malformed input tests
* recovery tests
* continuation handling tests

The parser/analyzer should be testable independently of the LSP.

Preferred:

* readable AST assertions
* snapshot-like diagnostics tests

---

# Error Recovery Philosophy

Parser/analyzer should recover gracefully whenever possible.

Goals:

* continue after errors
* collect multiple diagnostics
* preserve editor usability

A malformed statement should not prevent analysis of later statements.

---

# Performance Philosophy

Prioritize:

* correctness
* maintainability
* debuggability

before:

* micro-optimizations

Optimization should only occur after profiling.

Avoid premature complexity.

---

# Future Enterprise Features

Planned future capabilities:

* PROC expansion
* INCLUDE support
* symbolic resolution
* IF/THEN/ELSE support
* JES2/JES3 semantics
* dataset validation
* catalog lookup
* RACF-aware checks
* workspace indexing
* cross-file symbol references
* hover documentation
* semantic navigation

These features should preserve existing architectural boundaries.

---

# Editor Philosophy

The project is editor-agnostic.

Current target:

* Neovim/Vim

Future support may include:

* VS Code
* Helix
* Emacs
* Zowe integrations
* ISPF-adjacent tooling

The core compiler layers must remain independent of any specific editor ecosystem.

---

# Transport Philosophy

Preferred transport:

* stdio

Reasons:

* simplicity
* portability
* SSH friendliness
* USS compatibility
* lower operational complexity

Avoid:

* HTTP servers
* WebSocket servers
* custom transports

unless required later.

---

# Coding Guidelines

Preferred:

* explicit code
* boring abstractions
* readable control flow
* strong comments around JCL edge cases

Avoid:

* clever parser tricks
* hidden control flow
* excessive macro usage
* over-generalized abstractions

JCL complexity already provides enough difficulty.

---

# Architectural Rules Summary

NEVER:

* mix semantic logic into parser
* mix transport logic into analyzer
* duplicate semantic rules across layers
* introduce Linux-only assumptions
* couple LSP types into compiler core

ALWAYS:

* preserve layer separation
* preserve portability
* prefer deterministic behavior
* prioritize maintainability
* keep transport thin

# Semantic Entity Resolution Layer

The semantic analyzer owns semantic entity extraction and resolution.

Responsibilities include:
- semantic entity collection
- source span association
- semantic indexing
- position-based semantic lookup

This layer exists to support:
- hover
- references
- rename
- go-to-definition
- workspace symbol indexing

The semantic resolver must:
- remain editor-agnostic
- remain transport-agnostic
- derive entities from AST/analyzer structures
- avoid regex-only text scanning

LSP transport layers may query semantic entities,
but must not implement semantic resolution logic themselves.

# Hover Transport Layer

The LSP backend is responsible for:

- receiving hover requests
- converting editor positions into analyzer queries
- rendering HoverContent into LSP-compatible output

The backend must NOT:

- implement semantic hover logic
- contain semantic documentation knowledge (keyword docs, parameter docs, program docs)
- classify semantic entities itself (e.g., determine that a JOB keyword is a keyword)

Hover semantic knowledge belongs to the analyzer/domain layer.

## Data Flow

```text
Editor (cursor position)
    ↓
LSP Backend (textDocument/hover)
    ↓
1. Convert 0-based LSP position → 1-based analyzer position
2. Call AnalysisResult::resolve_at_position(line, col)
    ↓
SemanticEntity
    ↓
3. Call HoverProvider::hover_for_entity(entity)
    ↓
HoverContent (plain strings, no markdown, no LSP types)
    ↓
4. Render HoverContent to markdown
5. Build lsp_types::Hover response
    ↓
Editor (hover popup)
```

## Why This Separation

Keeping hover semantic knowledge in the analyzer layer:

- prevents duplication of documentation across tools (LSP, CLI, web)
- keeps documentation derivable from entities without LSP infrastructure
- makes documentation testable without running an LSP server
- allows reuse in non-LSP contexts (CLI explanations, batch docs)
- prevents architecture drift as documentation grows

Future additions to hover content (IBM doc links, enterprise annotations,
dataset metadata) must follow this same layer separation:
semantic content in analyzer, rendering in transport.

# Symbol Navigation

The semantic analyzer owns:

- symbol declaration tracking (where a name is defined)
- symbol indexing (collecting all named entities)
- symbol resolution (mapping a reference to its declaration)
- definition lookup

The transport layer may expose:

- go-to-definition
- references
- rename

but must NOT implement symbol semantics itself. The LSP backend
should query the analyzer for symbol information and convert
results to the LSP wire format only.
