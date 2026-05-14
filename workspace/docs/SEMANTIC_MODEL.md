# JCL Semantic Model

## Purpose

This document defines the semantic model used by the JCL Language Server.

It exists to ensure:

* semantic consistency
* predictable editor behavior
* maintainable language tooling
* stable symbol classification
* coherent completion/hover behavior

This document intentionally focuses on:

* semantic meaning
* symbol behavior
* language concepts

rather than parser implementation details.

---

# Core Philosophy

The semantic model should prioritize:

* enterprise usability
* predictability
* readability
* editor ergonomics
* maintainability

over:

* theoretical language purity
* overly clever abstractions
* excessive semantic granularity

JCL is operational infrastructure language, not a general-purpose programming language.

Semantic modeling should reflect operational meaning.

---

# Semantic Layer Responsibilities

The semantic layer is responsible for:

* symbol extraction
* semantic diagnostics
* semantic token classification
* completion context
* hover metadata
* reference tracking
* future workspace indexing

The semantic layer consumes:

* AST
* parser output

The semantic layer must NOT:

* parse text directly
* perform transport/LSP logic
* depend on editor APIs

---

# Core Semantic Entities

The following entities exist in the semantic model.

---

# 1. Job

Example:

```jcl id="jobexample"
//PAYROLL JOB CLASS=A
```

Represents:

* top-level execution unit
* JES submission identity
* execution container

Semantic properties:

* unique per file
* top-level namespace boundary

Recommended semantic token:

* namespace

Recommended symbol kind:

* Job

---

# 2. Step

Example:

```jcl id="stepexample"
//STEP01 EXEC PGM=IEFBR14
```

Represents:

* executable workflow step
* procedural execution node

Semantic properties:

* ordered execution
* execution dependency participant
* DD ownership boundary

Recommended semantic token:

* function

Reason:
steps behave operationally similar to executable procedures/functions.

Recommended symbol kind:

* Step

---

# 3. DD Statement

Example:

```jcl id="ddexample"
//SYSUT1 DD DSN=INPUT.FILE
```

Represents:

* named data resource binding
* runtime resource handle

Semantic properties:

* scoped to step
* referenced operationally by program execution
* acts similarly to named variables/resources

Recommended semantic token:

* variable

Recommended symbol kind:

* DD

Reason:
DD names behave more like runtime variables/resources than properties.

---

# 4. Parameters

Example:

```jcl id="paramexample2"
PGM=
DSN=
DISP=
SPACE=
```

Represents:

* statement configuration attributes

Semantic properties:

* modify statement behavior
* declarative metadata

Recommended semantic token:

* property

Reason:
parameters behave similarly to object/configuration properties.

---

# 5. Symbolic Variables

Example:

```jcl id="symbolexample"
// SET ENV=PROD
```

or:

```jcl id="symbolexample2"
DSN=&ENV..DATA
```

Represents:

* symbolic substitution variables

Semantic properties:

* reusable configuration inputs
* substitution-time entities

Recommended semantic token:

* parameter

Alternative acceptable token:

* variable

Preferred:

* parameter

Reason:
symbolics usually represent configurable execution inputs.

Recommended symbol kind:

* SymbolicVariable

---

# 6. Programs

Example:

```jcl id="programexample"
PGM=IEFBR14
```

Represents:

* executable program reference

Semantic properties:

* external execution target
* callable entity

Recommended semantic token:

* function

Alternative acceptable token:

* type

Preferred:

* function

Reason:
program invocation behaves operationally like callable execution.

---

# 7. Procedures (PROC)

Example:

```jcl id="procexample"
//MYPROC PROC
```

Represents:

* reusable workflow template

Semantic properties:

* reusable execution abstraction
* callable workflow structure

Recommended semantic token:

* function

Recommended symbol kind:

* Procedure

---

# 8. Dataset Names

Example:

```jcl id="dsnexample"
DSN='MY.DATA.SET'
```

Represents:

* external storage resource identifier

Semantic properties:

* opaque external resource name

Recommended semantic token:

* string

Reason:
datasets are primarily external resource literals.

Future enterprise enhancement:
optional dedicated dataset semantic classification.

---

# 9. Keywords

Examples:

```jcl id="keywordexamples"
JOB
EXEC
DD
PROC
PEND
SET
IF
THEN
ELSE
ENDIF
```

Represents:

* core language syntax constructs

Recommended semantic token:

* keyword

---

# 10. Comments

Example:

```jcl id="commentexample2"
//* comment
```

Represents:

* non-executable metadata

Recommended semantic token:

* comment

---

# Semantic Token Mapping

Recommended default mapping:

| JCL Concept          | LSP Semantic Token |
| -------------------- | ------------------ |
| JOB/EXEC/DD keywords | keyword            |
| Job names            | namespace          |
| Step names           | function           |
| DD names             | variable           |
| Parameters           | property           |
| Symbolic variables   | parameter          |
| Programs             | function           |
| PROC names           | function           |
| Dataset literals     | string             |
| Comments             | comment            |

---

# Semantic Scope Rules

## Job Scope

A JOB statement establishes:

* top-level semantic scope

---

## Step Scope

EXEC establishes:

* DD namespace boundary
* step-local resources

DD names should generally be unique within step scope.

---

## Symbolic Scope

SET variables may later support:

* file scope
* PROC scope
* INCLUDE scope

Future semantic expansion required.

---

# Semantic Diagnostics

The semantic layer is responsible for:

* duplicate JOB cards
* duplicate DD names
* malformed EXEC statements
* duplicate symbolic definitions
* invalid statement relationships

Semantic diagnostics must remain separate from syntax diagnostics.

---

# Completion Semantics

Completion should derive from:

* parser context
* semantic scope
* symbol tables

Avoid:

* regex-only completion
* line-only heuristics

Completion categories:

* statement keywords
* parameters
* symbols
* future datasets/procedures

---

# Hover Semantics

Future hover behavior should derive from:

* semantic entities
* symbol metadata
* analyzer results

Examples:

* DD hover → dataset usage info
* EXEC hover → program metadata
* symbolic hover → resolved values

---

# Future Semantic Expansion

Planned future semantic entities:

* INCLUDE members
* PROC expansion
* IF/THEN flow blocks
* symbolic resolution graphs
* dataset lineage
* JES2/JES3 semantics
* RACF-aware semantics
* cross-file references
* workspace symbol indexing

These additions should preserve:

* deterministic behavior
* semantic layering
* analyzer isolation

---

# Semantic Stability Principle

Semantic token classifications should remain relatively stable over time.

Changing classifications:

* changes editor appearance
* changes user expectations
* may impact themes

Therefore semantic category changes should be intentional and documented.

---

# Semantic Token Philosophy

Semantic highlighting is intended to:

* enhance readability
* reinforce operational meaning
* improve workflow comprehension

It is NOT intended to:

* replace syntax highlighting
* maximize color count
* produce visual noise

Traditional Vim syntax highlighting remains important and complementary.

---

# Enterprise Design Goal

The semantic model should eventually support:

* enterprise-scale JCL navigation
* operational workflow understanding
* cross-job analysis
* reusable procedure analysis
* dataset dependency tracking
* migration tooling
* batch modernization workflows

without requiring architectural redesign.

---

# Architectural Rules

NEVER:

* generate semantic meaning from regexes alone
* duplicate parser logic inside semantic layer
* leak editor-specific concepts into analyzer
* mix transport logic with semantic analysis

ALWAYS:

* derive semantics from AST/analyzer structures
* preserve deterministic classification
* prefer readability over abstraction complexity
* document semantic category decisions

# Semantic Entity Resolution

Semantic entities must support:
- source range tracking
- cursor-position lookup
- future symbol navigation features

Each semantic entity should retain:
- semantic category
- source span
- optional metadata

Semantic entities are intended for reuse across:
- semantic highlighting
- hover
- references
- rename
- go-to-definition
- workspace indexing

Resolution should derive from:
- AST
- semantic analyzer structures

NOT from:
- regex-only scanning
- editor-specific APIs
- transport-layer logic

# Symbol Identity

Semantic entities may participate in:

- declarations
- references
- scope resolution
- symbol navigation

Examples:

- step names define executable step symbols
- DD names define resource symbols
- symbolic variables define substitution symbols

Future navigation features should derive from semantic symbol
infrastructure rather than text matching.
