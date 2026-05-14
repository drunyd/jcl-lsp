//! Semantic entity model for JCL analysis.
//!
//! # Purpose
//!
//! Semantic entities represent meaningful JCL constructs that can be
//! the target of editor features such as hover, go-to-definition,
//! references, and rename. Each entity preserves its source location
//! and semantic category, enabling position-based resolution.
//!
//! This is foundational infrastructure for:
//!
//! - **Hover**: Show type information and documentation for the entity
//!   at cursor position
//! - **Go-to-definition**: Navigate to an entity's definition site
//! - **References**: Find all usages of the entity
//! - **Rename**: Safely rename the entity across the file
//! - **Symbol indexing**: List all semantic entities for workspace
//!   overview and navig
//!
//! # Architecture
//!
//! Entities are extracted during semantic analysis by walking the AST
//! alongside other analysis passes (diagnostics, symbol extraction).
//! They are stored in [`AnalysisResult`] and can be queried by source
//! position via [`AnalysisResult::resolve_at_position`].
//!
//! The extraction logic mirrors the semantic token classification from
//! the LSP layer but operates purely on AST structures without any
//! LSP or editor concepts.
//!
//! # Layering
//!
//! The entity model belongs entirely to the semantic analysis layer:
//!
//! - No LSP types are used internally
//! - No transport-specific logic (stdio, HTTP, etc.)
//! - No editor-specific assumptions (Neovim, VS Code, etc.)
//! - Pure function of the AST: same input always produces same entities
//!
//! The LSP layer converts between editor positions (0-based) and
//! analyzer positions (1-based) when calling the resolver API.
//!
//! # Extensibility
//!
//! New entity variants can be added as the analyzer gains understanding
//! of more JCL constructs (e.g., PROC parameters, INCLUDE members,
//! JES-specific entities). Each variant needs:
//!
//! 1. A variant in [`SemanticEntity`]
//! 2. Extraction logic in the corresponding analyzer visitor method
//! 3. Updated position resolution (automatic via [`Span::contains`])

use jcl_common::Span;

/// A semantically meaningful JCL construct with source location.
///
/// Each variant corresponds to a JCL concept that can serve as
/// a target for code intelligence features. Variants map to the
/// semantic token categories defined in `docs/SEMANTIC_MODEL.md`:
///
/// | Entity Variant     | Semantic Token | JCL Concept Example          |
/// |--------------------|----------------|------------------------------|
/// | `JobName`          | namespace      | `MYJOB` in `//MYJOB JOB`    |
/// | `StepName`         | function       | `STEP1` in `//STEP1 EXEC`   |
/// | `DdName`           | variable       | `SYSUT1` in `//SYSUT1 DD`   |
/// | `Parameter`        | property       | `PGM`, `DSN`, `DISP`        |
/// | `Program`          | function       | `IEFBR14` in `PGM=IEFBR14`  |
/// | `SymbolicVariable` | parameter      | `&SYSUID`, `&&TEMP`         |
/// | `Keyword`          | keyword        | `JOB`, `EXEC`, `DD`, `SET`  |
#[derive(Debug, Clone, PartialEq)]
pub enum SemanticEntity {
    /// Job name: `MYJOB` in `//MYJOB JOB`
    JobName(EntityInfo),
    /// Step name: `STEP1` in `//STEP1 EXEC`
    StepName(EntityInfo),
    /// DD name: `SYSUT1` in `//SYSUT1 DD`
    DdName(EntityInfo),
    /// Parameter keyword: `PGM`, `DSN`, `DISP`, `SPACE`, `CLASS`, `SYSOUT`, etc.
    /// These are the keyword portion of `KEYWORD=VALUE` pairs.
    Parameter(EntityInfo),
    /// Program or procedure name: `IEFBR14` in `PGM=IEFBR14`, `MYPROC` in `PROC=MYPROC`
    Program(EntityInfo),
    /// Symbolic variable: `&SYSUID`, `&&TEMP`, `&ENV` (including `&` prefix)
    SymbolicVariable(EntityInfo),
    /// JCL keyword: `JOB`, `EXEC`, `DD`, `PROC`, `PEND`, `SET`, `IF`, `THEN`, `ELSE`, `ENDIF`
    Keyword(EntityInfo),
}

impl SemanticEntity {
    /// Returns the metadata for this entity.
    pub fn info(&self) -> &EntityInfo {
        match self {
            SemanticEntity::JobName(info)
            | SemanticEntity::StepName(info)
            | SemanticEntity::DdName(info)
            | SemanticEntity::Parameter(info)
            | SemanticEntity::Program(info)
            | SemanticEntity::SymbolicVariable(info)
            | SemanticEntity::Keyword(info) => info,
        }
    }

    /// Returns the source span of this entity.
    pub fn span(&self) -> &Span {
        &self.info().span
    }

    /// Returns the display name of this entity.
    pub fn name(&self) -> &str {
        &self.info().name
    }
}

/// Metadata associated with a semantic entity.
///
/// Preserves source location for position resolution and stores
/// the entity's display name for future hover/reference features.
#[derive(Debug, Clone, PartialEq)]
pub struct EntityInfo {
    /// Source span of the entity in the original text
    pub span: Span,
    /// Display name of the entity
    pub name: String,
}

impl EntityInfo {
    /// Creates a new entity info with the given span and name.
    pub fn new(span: Span, name: impl Into<String>) -> Self {
        Self {
            span,
            name: name.into(),
        }
    }
}

// ── Symbolic variable extraction ────────────────────────────

/// Scans an identifier value for `&`-prefixed symbolic variables
/// (`&VAR`, `&&TEMP`) and pushes a [`SemanticEntity::SymbolicVariable`]
/// for each found.
///
/// The JCL lexer tokenizes `&NAME` and `&&NAME` as a single `Identifier`
/// token, so symbolic variables appear embedded within identifier AST values.
/// This function finds them by scanning the identifier text and computing
/// sub-spans for each `&`-prefixed variable.
///
/// Uses `is_symvar_continue` (which excludes `.` and `-`) so that
/// only the variable name portion is used — not the literal suffix
/// (e.g., `&ENV` in `&ENV.DATA`, not `&ENV.DATA`).
pub fn extract_symbolic_variables(text: &str, span: &Span, entities: &mut Vec<SemanticEntity>) {
    if !text.contains('&') {
        return;
    }
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        if bytes[i] == b'&' {
            let var_start = i;
            i += 1;
            if i < len && bytes[i] == b'&' {
                i += 1;
            }
            if i < len && is_ident_start(bytes[i] as char) {
                i += 1;
                while i < len && is_symvar_continue(bytes[i] as char) {
                    i += 1;
                }
                let var_len = (i - var_start) as u32;
                if var_len >= 2 {
                    let sub_offset = span.offset + var_start as u32;
                    let var_span = Span::new(
                        sub_offset,
                        span.line,
                        span.column + var_start as u32,
                        var_len,
                    );
                    let var_name = &text[var_start..i];
                    entities.push(SemanticEntity::SymbolicVariable(EntityInfo::new(
                        var_span,
                        var_name.to_string(),
                    )));
                }
            }
        } else {
            i += 1;
        }
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic()
        || c.is_ascii_digit()
        || c == '_'
        || c == '$'
        || c == '#'
        || c == '@'
}

fn is_symvar_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '#' || c == '@'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_entity_info_creation() {
        let span = Span::new(0, 1, 1, 5);
        let info = EntityInfo::new(span, "MYJOB");
        assert_eq!(info.name, "MYJOB");
        assert_eq!(info.span, span);
    }

    #[test]
    fn test_semantic_entity_info_accessor() {
        let span = Span::new(2, 1, 3, 5);
        let entity = SemanticEntity::JobName(EntityInfo::new(span, "MYJOB"));
        assert_eq!(entity.name(), "MYJOB");
        assert_eq!(*entity.span(), span);
    }

    #[test]
    fn test_extract_symbolic_variables_simple() {
        let span = Span::new(10, 1, 5, 4);
        let mut entities = Vec::new();
        extract_symbolic_variables("&VAR", &span, &mut entities);
        assert_eq!(entities.len(), 1);
        match &entities[0] {
            SemanticEntity::SymbolicVariable(info) => {
                assert_eq!(info.name, "&VAR");
                assert_eq!(info.span.offset, 10);
                assert_eq!(info.span.length, 4);
            }
            _ => panic!("Expected SymbolicVariable"),
        }
    }

    #[test]
    fn test_extract_symbolic_variables_temporary() {
        let span = Span::new(10, 1, 5, 6);
        let mut entities = Vec::new();
        extract_symbolic_variables("&&TEMP", &span, &mut entities);
        assert_eq!(entities.len(), 1);
        match &entities[0] {
            SemanticEntity::SymbolicVariable(info) => {
                assert_eq!(info.name, "&&TEMP");
            }
            _ => panic!("Expected SymbolicVariable"),
        }
    }

    #[test]
    fn test_extract_symbolic_variables_embedded() {
        // &ENV in &ENV.DATA
        let span = Span::new(10, 1, 5, 9);
        let mut entities = Vec::new();
        extract_symbolic_variables("&ENV.DATA", &span, &mut entities);
        assert_eq!(entities.len(), 1);
        match &entities[0] {
            SemanticEntity::SymbolicVariable(info) => {
                assert_eq!(info.name, "&ENV");
                assert_eq!(info.span.length, 4);
            }
            _ => panic!("Expected SymbolicVariable"),
        }
    }

    #[test]
    fn test_extract_symbolic_variables_no_symbolic() {
        let span = Span::new(0, 1, 1, 5);
        let mut entities = Vec::new();
        extract_symbolic_variables("HELLO", &span, &mut entities);
        assert!(entities.is_empty());
    }

    #[test]
    fn test_entity_containment_in_bounds() {
        let span = Span::new(2, 1, 3, 5);
        // Position within span: line 1, columns 3-7 (1-based)
        assert!(span.contains(1, 3)); // first column
        assert!(span.contains(1, 4)); // middle
        assert!(span.contains(1, 7)); // last column (3+5-1)
    }

    #[test]
    fn test_entity_containment_out_of_bounds() {
        let span = Span::new(2, 1, 3, 5);
        assert!(!span.contains(1, 2)); // before span
        assert!(!span.contains(1, 8)); // after span
        assert!(!span.contains(2, 3)); // wrong line
    }
}
