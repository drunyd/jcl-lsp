//! JCL Abstract Syntax Tree (AST) types.
//!
//! ## Design
//!
//! The AST preserves source spans for every node, enabling precise
//! error reporting. Spans reference the original input by offset.
//!
//! ## Enterprise Extensibility
//!
//! The AST is designed for future features:
//! - `Value` variants can be extended with symbolic (&VAR) and
//!   arithmetic expressions
//! - `Parameter` can gain new variants for JES-specific syntax
//! - Statement types can be added for INCLUDE, OUTPUT, etc.
//!
//! ## Separation
//!
//! The AST is semantics-free:
//! - No dataset validation
//! - No JES interaction
//! - No filesystem access

use jcl_common::Span;

/// A complete JCL source file.
#[derive(Debug, Clone, PartialEq)]
pub struct JclFile {
    /// Parsed statements in order
    pub statements: Vec<Statement>,
    /// Input source span
    pub span: Span,
}

/// All JCL statement types.
#[derive(Debug, Clone, PartialEq)]
pub enum Statement {
    Job(JobStatement),
    Exec(ExecStatement),
    Dd(DdStatement),
    Set(SetStatement),
    Comment(CommentStatement),
}

impl Statement {
    /// Returns the span of this statement.
    pub fn span(&self) -> &Span {
        match self {
            Statement::Job(s) => &s.span,
            Statement::Exec(s) => &s.span,
            Statement::Dd(s) => &s.span,
            Statement::Set(s) => &s.span,
            Statement::Comment(s) => &s.span,
        }
    }
}

/// JOB statement: defines a job.
///
/// ```
/// //MYJOB  JOB  (ACCTINFO),'Programmer',CLASS=A
/// ```
///
/// The name is the job name (MYJOB). Everything after JOB is parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct JobStatement {
    /// Optional job name (first identifier after //)
    pub name: Option<String>,
    /// Span of the name identifier
    pub name_span: Option<Span>,
    /// Span of the JOB keyword
    pub keyword_span: Span,
    /// Statement parameters (accounting, programmer, class, etc.)
    pub params: Vec<Parameter>,
    /// Full span from // through end of statement
    pub span: Span,
}

/// EXEC statement: executes a program or procedure.
///
/// ```
/// //STEP1  EXEC  PGM=IEFBR14
/// //STEP2  EXEC  PROC=MYPROC
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ExecStatement {
    /// Optional step/proc step name
    pub name: Option<String>,
    /// Span of the name identifier
    pub name_span: Option<Span>,
    /// Span of the EXEC keyword
    pub keyword_span: Span,
    /// EXEC parameters (PGM=, PROC=, COND=, etc.)
    pub params: Vec<Parameter>,
    /// Full span
    pub span: Span,
}

/// DD statement: defines a dataset.
///
/// ```
/// //DD1    DD    DSN=MY.DATA,DISP=SHR,UNIT=SYSDA
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct DdStatement {
    /// Optional DD name
    pub name: Option<String>,
    /// Span of the name identifier
    pub name_span: Option<Span>,
    /// Span of the DD keyword
    pub keyword_span: Span,
    /// DD parameters (DSN=, DISP=, UNIT=, SPACE=, etc.)
    pub params: Vec<Parameter>,
    /// Whether this DD uses inline data (DD * or DD DATA)
    pub inline_data: bool,
    /// Full span
    pub span: Span,
}

/// SET statement: assigns symbolic parameter values.
///
/// ```
/// //       SET   SYMDEL=YES
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct SetStatement {
    /// Span of the SET keyword
    pub keyword_span: Span,
    /// SET parameters (keyword=value pairs)
    pub params: Vec<Parameter>,
    /// Full span
    pub span: Span,
}

/// Comment statement (//* line).
#[derive(Debug, Clone, PartialEq)]
pub struct CommentStatement {
    /// Comment text (includes leading/trailing whitespace from lexer)
    pub text: String,
    /// Full span including //* prefix
    pub span: Span,
}

// ── Parameters ───────────────────────────────────────────────

/// A parameter in a JCL statement.
///
/// JCL parameters can be:
/// - Positional: `VALUE` or `'VALUE'`
/// - Keyword: `KEYWORD=VALUE`
/// - Grouped: `(A,B,C)`
#[derive(Debug, Clone, PartialEq)]
pub enum Parameter {
    Keyword(KeywordParameter),
    Positional(PositionalParameter),
    /// Parenthesized list of sub-parameters
    Group(Vec<Parameter>, Span),
}

impl Parameter {
    /// Returns the span of this parameter.
    pub fn span(&self) -> Span {
        match self {
            Parameter::Keyword(p) => p.span,
            Parameter::Positional(p) => p.span,
            Parameter::Group(_, span) => *span,
        }
    }
}

/// A keyword=value parameter pair.
///
/// The value is optional: `KEYWORD=VALUE` or just `KEYWORD`.
#[derive(Debug, Clone, PartialEq)]
pub struct KeywordParameter {
    /// Parameter keyword name
    pub keyword: String,
    /// Parameter value, if present
    pub value: Option<Value>,
    /// Full span including keyword, =, and value
    pub span: Span,
}

/// A positional parameter.
///
/// Positioned by order rather than a keyword name.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionalParameter {
    /// The parameter value
    pub value: Value,
    /// Span of the parameter
    pub span: Span,
}

/// A parameter value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Unquoted identifier: `CLASS`, `A`, `IEFBR14`
    Identifier(String, Span),
    /// Single-quoted string: `'Programmer name'`
    String(String, Span),
    /// Parenthesized sub-parameter group: `(CYL,10)` as a value
    /// Used for KEYWORD=(A,B) syntax
    Group(Vec<Parameter>, Span),
    // Future: Number, Symbolic(&VAR), Arithmetic, etc.
}

impl Value {
    /// Returns the span of this value.
    pub fn span(&self) -> &Span {
        match self {
            Value::Identifier(_, span) => span,
            Value::String(_, span) => span,
            Value::Group(_, span) => span,
        }
    }
}
