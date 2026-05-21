//! Hover domain model and provider for JCL semantic entities.
//!
//! # Purpose
//!
//! The hover infrastructure converts [`SemanticEntity`] instances into
//! structured [`HoverContent`] suitable for later rendering by any
//! transport layer (LSP, CLI, web, etc.). This separation keeps:
//!
//! - **Semantic knowledge** in the analyzer layer (here)
//! - **Formatting concerns** in the transport layer (markdown, HTML, etc.)
//! - **Editor integration** in the LSP/editor layer
//!
//! # Architecture
//!
//! The hover provider belongs entirely to the semantic analysis layer:
//!
//! - No LSP types are used internally
//! - No markdown rendering is performed
//! - No editor-specific assumptions (Neovim, VS Code, etc.)
//! - No transport-specific logic (stdio, HTTP, etc.)
//!
//! The LSP layer will later:
//!
//! 1. Resolve an entity via [`AnalysisResult::resolve_at_position`]
//! 2. Call [`HoverProvider::hover_for_entity`] to get [`HoverContent`]
//! 3. Render the content as markdown for the LSP Hover response
//!
//! # Future Reuse
//!
//! The same [`HoverProvider`] can be used for:
//!
//! - LSP `textDocument/hover` (via markdown rendering in transport layer)
//! - CLI `jcl explain <position>` commands
//! - Batch documentation generation
//! - Web-based JCL explorers
//! - IDE-agnostic tooling
//!
//! # Extensibility
//!
//! The built-in documentation tables (keywords, parameters, programs)
//! can be extended without architectural changes:
//!
//! 1. Add the entity name to the appropriate match arm
//! 2. Add descriptive content in [`HoverContent`] fields
//! 3. Tests update automatically (add new assertions)
//!
//! Future enterprise metadata (PROC documentation, dataset lineage,
//! JES semantics) can be layered on top via the symbol metadata
//! hooks already present in [`HoverContent`].

use crate::entity::{SemanticEntity, EntityInfo};

/// Categorizes the semantic kind of hover content.
///
/// Maps to [`SemanticEntity`] variants but is a separate type so that
/// hover can define its own presentation categories independent of
/// the entity model. For example, multiple entity variants may map
/// to the same hover kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoverKind {
    /// A JCL keyword: `JOB`, `EXEC`, `DD`, `IF`, etc.
    Keyword,
    /// A step name: `STEP1` in `//STEP1 EXEC`
    Step,
    /// A program name: `IEFBR14` in `PGM=IEFBR14`
    Program,
    /// A parameter keyword: `PGM`, `DSN`, `DISP`, etc.
    Parameter,
    /// A symbolic variable: `&SYSUID`, `&&TEMP`
    SymbolicVariable,
    /// A job name: `MYJOB` in `//MYJOB JOB`
    Job,
    /// A DD name: `SYSUT1` in `//SYSUT1 DD`
    Dd,
}

/// Structured hover information derived from a semantic entity.
///
/// All fields are plain strings — no markdown, no HTML, no LSP types.
/// The transport layer is responsible for rendering this content
/// into the appropriate format (e.g., markdown for LSP hover).
///
/// # Fields
///
/// * `kind` — Semantic category for icon/classification by the editor
/// * `title` — One-line title (e.g., "JCL Parameter: DSN")
/// * `summary` — Concise operational description
/// * `details` — Extended documentation points (one per entry)
/// * `examples` — JCL snippet examples showing usage
///
/// # Future Extensibility
///
/// Fields can be added for:
/// - IBM documentation references
/// - Dataset metadata
/// - Cross-file reference links
/// - Enterprise annotations
///   without breaking existing consumers.
#[derive(Debug, Clone)]
pub struct HoverContent {
    /// Semantic category of the hovered entity
    pub kind: HoverKind,
    /// Short title describing what was hovered
    pub title: String,
    /// Concise operational description (1-3 sentences)
    pub summary: String,
    /// Extended documentation points for detailed hover views
    pub details: Vec<String>,
    /// JCL usage examples showing the entity in context
    pub examples: Vec<String>,
}

impl HoverContent {
    /// Creates a new hover content with the given fields.
    pub fn new(
        kind: HoverKind,
        title: impl Into<String>,
        summary: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            title: title.into(),
            summary: summary.into(),
            details: Vec::new(),
            examples: Vec::new(),
        }
    }

    /// Adds a detail point to this hover content.
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.details.push(detail.into());
        self
    }

    /// Adds an example snippet to this hover content.
    pub fn with_example(mut self, example: impl Into<String>) -> Self {
        self.examples.push(example.into());
        self
    }
}

/// Generates hover information from semantic entities.
///
/// The provider maps [`SemanticEntity`] variants and names to
/// structured [`HoverContent`]. It contains built-in documentation
/// for well-known JCL keywords, parameters, and programs.
///
/// # Determinism
///
/// Given the same entity, `hover_for_entity` always returns the same
/// content. No filesystem access, network calls, or external state.
///
/// # Usage
///
/// ```ignore
/// let provider = HoverProvider::new();
/// let result = jcl_analyzer::analyze("//MYJOB JOB");
/// if let Some(entity) = result.resolve_at_position(1, 4) {
///     if let Some(content) = provider.hover_for_entity(entity) {
///         println!("{}: {}", content.kind, content.title);
///     }
/// }
/// ```
#[derive(Debug, Clone)]
pub struct HoverProvider {
    // Future: symbol tables, cross-reference data, PROC documentation,
    // dataset metadata, enterprise annotations
}

impl HoverProvider {
    /// Creates a new hover provider.
    pub fn new() -> Self {
        Self {}
    }

    /// Returns hover content for the given semantic entity.
    ///
    /// Returns `None` for entities without associated documentation
    /// (e.g., unrecognized program names). The LSP layer can fall
    /// back to a generic description in that case.
    pub fn hover_for_entity(&self, entity: &SemanticEntity) -> Option<HoverContent> {
        match entity {
            SemanticEntity::Keyword(info) => self.hover_keyword(info),
            SemanticEntity::Parameter(info) => self.hover_parameter(info),
            SemanticEntity::Program(info) => self.hover_program(info),
            SemanticEntity::JobName(info) => Some(self.hover_job_name(info)),
            SemanticEntity::StepName(info) => Some(self.hover_step_name(info)),
            SemanticEntity::DdName(info) => Some(self.hover_dd_name(info)),
            SemanticEntity::SymbolicVariable(info) => Some(self.hover_symbolic(info)),
        }
    }

    /// Produces hover content for a JCL keyword entity.
    fn hover_keyword(&self, info: &EntityInfo) -> Option<HoverContent> {
        match info.name.as_str() {
            "JOB" => Some(HoverContent::new(
                HoverKind::Keyword,
                "JCL Keyword: JOB",
                "Defines a job — the top-level execution unit submitted to JES \
                 (Job Entry Subsystem). Every JCL file must contain exactly \
                 one JOB statement, placed before any EXEC or DD statements.",
            )
            .with_detail("Establishes job identity for JES submission and spool tracking")
            .with_detail("Supports accounting information, programmer name, and job-wide defaults")
            .with_detail("Common parameters: CLASS, MSGCLASS, MSGLEVEL, NOTIFY, REGION")
                .with_example("//MYJOB  JOB  (ACCT123),'PROGRAMMER',CLASS=A,MSGCLASS=X")),

            "EXEC" => Some(HoverContent::new(
                HoverKind::Keyword,
                "JCL Keyword: EXEC",
                "Defines an execution step — invokes a program or procedure. \
                 Each EXEC statement represents one step in the job's procedural workflow.",
            )
            .with_detail("Steps execute sequentially within a job (unless COND controls flow)")
            .with_detail("Must specify PGM= for a program, PROC= for a cataloged procedure")
            .with_detail("Positional parameters can specify an in-stream procedure name")
                .with_example("//STEP1  EXEC  PGM=IEFBR14")
                .with_example("//STEP2  EXEC  PROC=MYPROC")
                .with_example("//STEP3  EXEC  MYPROC")),

            "DD" => Some(HoverContent::new(
                HoverKind::Keyword,
                "JCL Keyword: DD",
                "Defines a data definition — describes a dataset or resource \
                 used by the preceding EXEC step. DD statements bind data \
                 resources to the program's runtime environment.",
            )
            .with_detail("Scoped to the preceding EXEC step; DD names must be unique within a step")
            .with_detail("Supports DSN for datasets, DUMMY for null files, * for inline data")
            .with_detail("Common parameters: DSN, DISP, UNIT, SPACE, DCB, SYSOUT")
                .with_example("//SYSUT1  DD  DSN=MY.DATA.SET,DISP=SHR")
                .with_example("//SYSPRINT DD  SYSOUT=*")
                .with_example("//SORTIN   DD  DUMMY")),

            "PROC" => Some(HoverContent::new(
                HoverKind::Keyword,
                "JCL Keyword: PROC",
                "Marks the beginning of an in-stream procedure definition. \
                 PROC groups multiple JCL statements into a reusable template \
                 that can be invoked by EXEC statements.",
            )
            .with_detail("Must be terminated by a PEND statement")
            .with_detail("Supports symbolic parameters for flexible reuse")
            .with_detail("Can be placed anywhere in the job after the JOB statement")
                .with_example("//MYPROC  PROC  &DSN=DEFAULT")
                .with_example("//STEP1   EXEC  PGM=IEFBR14")
                .with_example("//         PEND")),

            "PEND" => Some(HoverContent::new(
                HoverKind::Keyword,
                "JCL Keyword: PEND",
                "Marks the end of an in-stream procedure definition started by PROC.",
            )
            .with_detail("Must appear after all statements in the procedure body")
            .with_detail("No operands are allowed on the PEND statement")
                .with_example("//         PEND")),

            "IF" => Some(HoverContent::new(
                HoverKind::Keyword,
                "JCL Keyword: IF",
                "Begins a conditional execution block. The IF statement evaluates \
                 a condition (typically based on step return codes) and executes \
                 the THEN branch if true, optionally the ELSE branch if false.",
            )
            .with_detail("Condition format: (stepname.RC operator value)")
            .with_detail("Operators: EQ, NE, LT, LE, GT, GE, AND, OR")
            .with_detail("Must be closed by ENDIF; ELSE is optional")
                .with_example("// IF (STEP1.RC > 4) THEN")
                .with_example("//   IF (STEP2.RC = 0) THEN")),

            "THEN" => Some(HoverContent::new(
                HoverKind::Keyword,
                "JCL Keyword: THEN",
                "Marks the start of the true-branch in an IF/THEN/ELSE/ENDIF block. \
                 Statements following THEN are executed when the IF condition is true.",
            )
            .with_detail("Must follow an IF condition on the same logical line")
            .with_detail("The THEN keyword itself does not take operands")
                .with_example("// IF (RC > 4) THEN")),

            "ELSE" => Some(HoverContent::new(
                HoverKind::Keyword,
                "JCL Keyword: ELSE",
                "Marks the start of the false-branch in an IF/THEN/ELSE/ENDIF block. \
                 Statements following ELSE are executed when the IF condition is false.",
            )
            .with_detail("Optional — IF/THEN can appear without ELSE")
            .with_detail("Must not have operands on the ELSE statement")
                .with_example("// IF (RC > 4) THEN")
                .with_example("//   ... true branch ...")
                .with_example("// ELSE")
                .with_example("//   ... false branch ...")
                .with_example("// ENDIF")),

            "ENDIF" => Some(HoverContent::new(
                HoverKind::Keyword,
                "JCL Keyword: ENDIF",
                "Closes an IF/THEN/ELSE/ENDIF conditional block. \
                 Every IF statement must have a matching ENDIF.",
            )
            .with_detail("Must appear after all THEN/ELSE body statements")
            .with_detail("No operands are allowed on the ENDIF statement")
                .with_example("// ENDIF")),

            "SET" => Some(HoverContent::new(
                HoverKind::Keyword,
                "JCL Keyword: SET",
                "Defines or overrides symbolic variable values for the job or procedure. \
                 SET statements are processed at JES interpretation time, before \
                 any step execution begins.",
            )
            .with_detail("Variables are referenced as &NAME throughout the JCL")
            .with_detail("Can appear multiple times; later definitions override earlier ones")
            .with_detail("Symbolic substitution happens before step execution")
                .with_example("//  SET  ENV=PROD")
                .with_example("//  SET  DSN=&ENV..DATA")),

            _ => None,
        }
    }

    /// Produces hover content for a parameter keyword entity.
    fn hover_parameter(&self, info: &EntityInfo) -> Option<HoverContent> {
        match info.name.as_str() {
            "PGM" => Some(HoverContent::new(
                HoverKind::Parameter,
                "EXEC Parameter: PGM",
                "Specifies the program name to execute in an EXEC statement. \
                 The named program must be available in the system's load library \
                 or STEPLIB concattenation.",
            )
            .with_detail("Required on EXEC unless PROC= or a positional procedure name is used")
            .with_detail("Program name is typically 1-8 characters in length")
                .with_example("//STEP1  EXEC  PGM=IEFBR14")),

            "DSN" => Some(HoverContent::new(
                HoverKind::Parameter,
                "DD Parameter: DSN",
                "Specifies the data set name (DSN) to be allocated or referenced. \
                 DSN identifies an existing or new dataset in the z/OS catalog.",
            )
            .with_detail("Can be a fully qualified name (MY.QUALIFIED.DATASET) or a temporary name (&&TEMP)")
            .with_detail("DSN type determines access method (sequential, PDS, PDSE, VSAM)")
            .with_detail("Temporary data sets use && prefix and are deleted at job end")
                .with_example("//DD1  DD  DSN=MY.PROD.DATA,DISP=SHR")
                .with_example("//DD2  DD  DSN=&&TEMP,DISP=(NEW,PASS)")),

            "DISP" => Some(HoverContent::new(
                HoverKind::Parameter,
                "DD Parameter: DISP",
                "Defines the data set disposition — how the dataset should be \
                 handled at step start and completion. DISP controls dataset \
                 allocation, retention, and deletion.",
            )
            .with_detail("Format: DISP=(status,normal-disp,cond-disp)")
            .with_detail("Status: SHR (shared), OLD (exclusive), NEW (create), MOD (extend)")
            .with_detail("Normal disposition: KEEP, DELETE, CATLG, UNCATLG, PASS")
            .with_detail("Conditional disposition: used when step fails")
                .with_example("//DD1  DD  DSN=MY.DATA,DISP=SHR")
                .with_example("//DD2  DD  DSN=&&TEMP,DISP=(NEW,PASS,DELETE)")),

            "SPACE" => Some(HoverContent::new(
                HoverKind::Parameter,
                "DD Parameter: SPACE",
                "Defines the space allocation for a new dataset on disk. \
                 Specifies primary and secondary space quantities and \
                 the allocation unit type.",
            )
            .with_detail("Format: SPACE=(type,(primary,secondary),directory)")
            .with_detail("Units: CYL (cylinders), TRK (tracks), BLKSIZE (blocks), or average record length")
            .with_detail("Directory parameter applies to PDS datasets")
                .with_example("//DD1  DD  DSN=NEW.DATA,DISP=(NEW,CATLG),")
                .with_example("//         SPACE=(CYL,(100,50),RLSE)")),

            "UNIT" => Some(HoverContent::new(
                HoverKind::Parameter,
                "DD Parameter: UNIT",
                "Specifies the device type or group name for dataset allocation. \
                 UNIT determines where the dataset is physically allocated.",
            )
            .with_detail("Common values: SYSDA (direct access), TAPE, VIO (virtual I/O)")
            .with_detail("Can specify a specific device number or esoteric name")
            .with_detail("Often omitted when DASD default is acceptable")
                .with_example("//DD1  DD  UNIT=SYSDA")
                .with_example("//DD2  DD  UNIT=TAPE")),

            "SYSOUT" => Some(HoverContent::new(
                HoverKind::Parameter,
                "DD Parameter: SYSOUT",
                "Directs DD output to the JES spool rather than to a disk dataset. \
                 SYSOUT is used for print output, reports, and program messages.",
            )
            .with_detail("Value specifies output class: A-Z (default), 0-9, or * (same as JOB)")
            .with_detail("Optional second parameter specifies destination (e.g., INTRDR, RDR)")
                .with_example("//SYSPRINT  DD  SYSOUT=*")
                .with_example("//REPORT    DD  SYSOUT=(A,INTRDR)")),

            "MSGCLASS" => Some(HoverContent::new(
                HoverKind::Parameter,
                "JOB Parameter: MSGCLASS",
                "Specifies the output class for JES job messages (job log). \
                 Controls where the system writes job-level output.",
            )
            .with_detail("Values: A-Z, 0-9 — defines the message output class")
            .with_detail("Affects how and where the job log is routed or printed")
            .with_detail("Separate from SYSOUT which controls program output messages")
                .with_example("//MYJOB  JOB  MSGCLASS=X")),

            "MSGLEVEL" => Some(HoverContent::new(
                HoverKind::Parameter,
                "JOB Parameter: MSGLEVEL",
                "Controls the level of detail in JES job messages. \
                 Specifies which statements and messages are included in the job log.",
            )
            .with_detail("Format: MSGLEVEL=(statements,messages)")
            .with_detail("Statements: 0 (JOB only), 1 (all), 2 (JOB + alloc/fail only)")
            .with_detail("Messages: 0 (no allocation messages), 1 (all messages)")
                .with_example("//MYJOB  JOB  MSGLEVEL=(1,1)")
                .with_example("//MYJOB  JOB  MSGLEVEL=(0,0)")),

            "CLASS" => Some(HoverContent::new(
                HoverKind::Parameter,
                "JOB or DD Parameter: CLASS",
                "For JOB: specifies the job class for JES scheduling. \
                 Job class determines which initiator and execution queue \
                 the job uses. For DD: specifies the SYSOUT output class.",
            )
            .with_detail("JOB CLASS values: A-Z, 0-9 — defines execution queue")
            .with_detail("DD CLASS is equivalent to SYSOUT=class (specifies output class)")
                .with_example("//MYJOB  JOB  CLASS=A")
                .with_example("//DD1    DD   SYSOUT=*,CLASS=B")),

            // ── COND ─────────────────────────────────────────────────────────
            //
            // COND is operationally confusing because its semantics are negative:
            // it specifies when to SKIP a step, not when to execute. This is the
            // opposite of most programming-language conditionals (if-then-execute),
            // which makes it a common source of errors for new JCL users.
            //
            // Examples are included to demonstrate the skip-vs-execute distinction
            // with concrete return-code comparisons. The relationship between
            // semantic understanding and hover education is critical here —
            // explaining what COND does in operational terms helps users
            // internalize the negative logic.
            //
            // COND can appear on both JOB (default for all steps) and EXEC
            // (overrides JOB-level for this step only).
            "COND" => Some(HoverContent::new(
                HoverKind::Parameter,
                "EXEC/JOB Parameter: COND",
                "Controls conditional step bypass behavior. \
                 Important: COND specifies when a step should be SKIPPED, \
                 not when it should run. This inverted logic is a common \
                 source of confusion in JCL programming.",
            )
            .with_detail("Format: COND=(return_code,operator) — compares prior step return codes")
            .with_detail("Operators: EQ (equal), NE (not equal), LT (less than), LE (less or equal), GT (greater than), GE (greater or equal)")
            .with_detail("COND=(0,NE) means: skip this step unless the previous step completed with RC=0")
            .with_detail("COND=(4,LT) means: skip this step if a previous step return code is less than 4")
            .with_detail("JOB-level COND sets default skip criteria for all steps")
            .with_detail("EXEC-level COND overrides JOB defaults for that specific step")
            .with_detail("If COND evaluates true, the step is bypassed; execution continues at next step or end-of-job")
                .with_example("//STEP2  EXEC  PGM=MYPROG,COND=(4,LT)")
                .with_example("//STEP2  EXEC  PGM=MYPROG,COND=(0,NE)")
                .with_example("//STEP2  EXEC  PGM=MYPROG,COND=EVEN")
                .with_example("//STEP2  EXEC  PGM=MYPROG,COND=ONLY")),

            _ => None,
        }
    }

    /// Produces hover content for a program name entity.
    fn hover_program(&self, info: &EntityInfo) -> Option<HoverContent> {
        match info.name.as_str() {
            "IEFBR14" => Some(HoverContent::new(
                HoverKind::Program,
                "z/OS Utility: IEFBR14",
                "A system utility program that performs no processing — it simply \
                 returns immediately with condition code 0 (or a code provided via \
                 the PARM parameter). IEFBR14 is commonly used to allocate or delete \
                 datasets at step level.",
            )
            .with_detail("Actually consists of just a BR 14 instruction (branch to register 14)")
            .with_detail("Used primarily for dataset allocation and deletion via DD statements")
            .with_detail("Dataset operations happen during JCL interpretation, not program execution")
            .with_detail("Can set return code via PARM: PGM=IEFBR14,PARM=4")
                .with_example("//ALLOCATE  EXEC  PGM=IEFBR14")
                .with_example("//DD1       DD    DSN=MY.DATA,DISP=(NEW,CATLG),UNIT=SYSDA")
                .with_example("//DELETE    EXEC  PGM=IEFBR14")
                .with_example("//DD2       DD    DSN=OLD.DATA,DISP=(OLD,DELETE)")),

            "IDCAMS" => Some(HoverContent::new(
                HoverKind::Program,
                "z/OS Utility: IDCAMS",
                "The Access Method Services utility — used to manage VSAM datasets, \
                 catalog entries, and perform dataset operations. IDCAMS reads \
                 control statements from SYSIN to define operations.",
            )
            .with_detail("Used for defining VSAM clusters, alternate indexes, and paths")
            .with_detail("Also used for catalog management: DEFINE, DELETE, REPRO, LISTCAT")
            .with_detail("Control statements are provided via SYSIN DD")
            .with_detail("Essential for VSAM dataset lifecycle management")
                .with_example("//DEFVSAM  EXEC  PGM=IDCAMS")
                .with_example("//SYSPRINT DD    SYSOUT=*")
                .with_example("//SYSIN    DD    *")
                .with_example("  DEFINE CLUSTER (NAME(MY.VSAM.KSDS) -")
                .with_example("    INDEXED KEYS(10 0) RECORDS(1000 100))")),

            "SORT" => Some(HoverContent::new(
                HoverKind::Program,
                "z/OS Utility: SORT",
                "The DFSORT (or SyncSORT) utility — used for sorting, merging, \
                 and copying sequential datasets. SORT is one of the most widely \
                 used utilities in mainframe batch processing.",
            )
            .with_detail("SORTIN defines input dataset(s); SORTOUT defines the output")
            .with_detail("SYSIN provides sort control fields and formatting instructions")
            .with_detail("Supports INCLUDE/OMIT conditions, SUM fields, and output reformatting")
            .with_detail("DFSORT is IBM's implementation; SyncSORT is an alternative vendor product")
                .with_example("//SORTSTEP EXEC  PGM=SORT")
                .with_example("//SORTIN   DD    DSN=INPUT.FILE,DISP=SHR")
                .with_example("//SORTOUT  DD    DSN=OUTPUT.FILE,DISP=(NEW,CATLG)")
                .with_example("//SYSOUT   DD    SYSOUT=*")
                .with_example("//SYSIN    DD    *")
                .with_example("  SORT FIELDS=(1,5,CH,A,10,8,CH,D)")),

            _ => None,
        }
    }

    /// Produces hover content for a job name entity.
    fn hover_job_name(&self, info: &EntityInfo) -> HoverContent {
        HoverContent::new(
            HoverKind::Job,
            format!("Job: {}", info.name),
            format!(
                "The job name '{}' identifies this job to JES for submission, \
                 spool tracking, and output retrieval. Each job in the system \
                 should have a unique name.",
                info.name
            ),
        )
        .with_detail("Job names are 1-8 alphanumeric characters, starting with a letter or national character ($, #, @)")
        .with_detail("Defines the top-level namespace boundary for the job's DD and step resources")
        .with_detail("Appears in JES spool output, job logs, and system messages")
    }

    /// Produces hover content for a step name entity.
    fn hover_step_name(&self, info: &EntityInfo) -> HoverContent {
        HoverContent::new(
            HoverKind::Step,
            format!("Step: {}", info.name),
            format!(
                "The step name '{}' identifies this EXEC step within the job. \
                 Steps execute sequentially (unless COND controls flow) and each \
                 defines a single program execution unit.",
                info.name
            ),
        )
        .with_detail("Step names are 1-8 characters and must be unique within a job")
        .with_detail("Can be referenced by COND parameters, IF conditions, and other JCL constructs")
        .with_detail("Each step owns its DD namespace — DD names need only be unique per step")
    }

    /// Produces hover content for a DD name entity.
    fn hover_dd_name(&self, info: &EntityInfo) -> HoverContent {
        HoverContent::new(
            HoverKind::Dd,
            format!("DD Name: {}", info.name),
            format!(
                "The DD name '{}' defines a data resource for the preceding \
                 EXEC step. DD names bind datasets, devices, or spool output \
                 to the program's runtime data streams.",
                info.name
            ),
        )
        .with_detail("DD names are 1-8 characters, unique within the current step scope")
        .with_detail("Matches the DD name expected by the executing program (e.g., SYSUT1, SORTIN, SYSPRINT)")
        .with_detail("Supports dataset, SYSOUT, DUMMY, inline data, and VIO allocations")
    }

    /// Produces hover content for a symbolic variable entity.
    fn hover_symbolic(&self, info: &EntityInfo) -> HoverContent {
        HoverContent::new(
            HoverKind::SymbolicVariable,
            format!("Symbolic Variable: {}", info.name),
            format!(
                "The symbolic variable '{}' is a substitution parameter resolved \
                 by JES before step execution. Symbolic variables allow parameterized \
                 JCL that adapts to different execution contexts.",
                info.name,
            ),
        )
        .with_detail("Defined by SET statements or passed as PROC parameters")
        .with_detail("Referenced as &NAME or &&TEMP throughout JCL text")
        .with_detail("Substitution happens during JES interpretation (pre-execution)")
        .with_detail("Temporary symbols (&&NAME) are scoped to the defining PROC")
            .with_example("//  SET  &ENV=PROD")
            .with_example("//DD1  DD  DSN=&ENV..DATA,DISP=SHR")
    }
}

impl Default for HoverProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::{EntityInfo, SemanticEntity};
    use jcl_common::Span;

    fn make_entity(kind: fn(EntityInfo) -> SemanticEntity, name: &str) -> SemanticEntity {
        kind(EntityInfo::new(Span::point(0, 1, 1), name))
    }

    fn assert_hover(
        provider: &HoverProvider,
        entity: &SemanticEntity,
        expected_kind: HoverKind,
        expected_title_prefix: &str,
    ) {
        let content = provider
            .hover_for_entity(entity)
            .unwrap_or_else(|| panic!("Expected hover for {entity:?}"));
        assert_eq!(content.kind, expected_kind);
        assert!(
            content.title.starts_with(expected_title_prefix),
            "Expected title starting with '{expected_title_prefix}', got '{}'",
            content.title,
        );
        assert!(!content.summary.is_empty(), "Summary should not be empty");
    }

    fn assert_no_hover(provider: &HoverProvider, entity: &SemanticEntity) {
        assert!(
            provider.hover_for_entity(entity).is_none(),
            "Expected no hover for '{:?}'",
            entity.name(),
        );
    }

    // ── Keyword hover ──────────────────────────────────────

    #[test]
    fn test_hover_keyword_job() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Keyword, "JOB");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Keyword);
        assert_eq!(content.title, "JCL Keyword: JOB");
        assert!(!content.summary.is_empty());
        assert!(!content.details.is_empty());
        assert!(!content.examples.is_empty());
    }

    #[test]
    fn test_hover_keyword_exec() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Keyword, "EXEC");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Keyword);
        assert_eq!(content.title, "JCL Keyword: EXEC");
    }

    #[test]
    fn test_hover_keyword_dd() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Keyword, "DD");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Keyword);
        assert_eq!(content.title, "JCL Keyword: DD");
    }

    #[test]
    fn test_hover_keyword_proc() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Keyword, "PROC");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Keyword);
        assert_eq!(content.title, "JCL Keyword: PROC");
    }

    #[test]
    fn test_hover_keyword_pend() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Keyword, "PEND");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Keyword);
        assert_eq!(content.title, "JCL Keyword: PEND");
    }

    #[test]
    fn test_hover_keyword_if() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Keyword, "IF");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Keyword);
        assert_eq!(content.title, "JCL Keyword: IF");
    }

    #[test]
    fn test_hover_keyword_then() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Keyword, "THEN");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Keyword);
        assert_eq!(content.title, "JCL Keyword: THEN");
    }

    #[test]
    fn test_hover_keyword_else() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Keyword, "ELSE");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Keyword);
        assert_eq!(content.title, "JCL Keyword: ELSE");
    }

    #[test]
    fn test_hover_keyword_endif() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Keyword, "ENDIF");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Keyword);
        assert_eq!(content.title, "JCL Keyword: ENDIF");
    }

    #[test]
    fn test_hover_keyword_set() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Keyword, "SET");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Keyword);
        assert_eq!(content.title, "JCL Keyword: SET");
    }

    #[test]
    fn test_hover_keyword_unknown() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Keyword, "UNKNOWN_KEYWORD");
        assert_no_hover(&provider, &entity);
    }

    // ── Parameter hover ────────────────────────────────────

    #[test]
    fn test_hover_parameter_pgm() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "PGM");
        assert_hover(&provider, &entity, HoverKind::Parameter, "EXEC Parameter: PGM");
    }

    #[test]
    fn test_hover_parameter_dsn() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "DSN");
        assert_hover(&provider, &entity, HoverKind::Parameter, "DD Parameter: DSN");
    }

    #[test]
    fn test_hover_parameter_disp() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "DISP");
        assert_hover(&provider, &entity, HoverKind::Parameter, "DD Parameter: DISP");
    }

    #[test]
    fn test_hover_parameter_space() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "SPACE");
        assert_hover(&provider, &entity, HoverKind::Parameter, "DD Parameter: SPACE");
    }

    #[test]
    fn test_hover_parameter_unit() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "UNIT");
        assert_hover(&provider, &entity, HoverKind::Parameter, "DD Parameter: UNIT");
    }

    #[test]
    fn test_hover_parameter_sysout() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "SYSOUT");
        assert_hover(&provider, &entity, HoverKind::Parameter, "DD Parameter: SYSOUT");
    }

    #[test]
    fn test_hover_parameter_msgclass() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "MSGCLASS");
        assert_hover(&provider, &entity, HoverKind::Parameter, "JOB Parameter: MSGCLASS");
    }

    #[test]
    fn test_hover_parameter_msglevel() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "MSGLEVEL");
        assert_hover(&provider, &entity, HoverKind::Parameter, "JOB Parameter: MSGLEVEL");
    }

    #[test]
    fn test_hover_parameter_class() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "CLASS");
        assert_hover(&provider, &entity, HoverKind::Parameter, "JOB or DD Parameter: CLASS");
    }

    #[test]
    fn test_hover_parameter_cond() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "COND");
        assert_hover(&provider, &entity, HoverKind::Parameter, "EXEC/JOB Parameter: COND");
    }

    #[test]
    fn test_hover_cond_clarifies_skip_semantics() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "COND");
        let content = provider.hover_for_entity(&entity).unwrap();
        // The summary must explain the critical skip-vs-execute distinction
        assert!(
            content.summary.contains("SKIPPED"),
            "COND hover must clarify that COND specifies when to SKIP, got: {}",
            content.summary,
        );
    }

    #[test]
    fn test_hover_cond_has_examples() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "COND");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert!(
            !content.examples.is_empty(),
            "COND hover must include examples",
        );
        // Examples should include the common (4,LT) and (0,NE) patterns
        let all_examples: String = content.examples.join(" ");
        assert!(all_examples.contains("4,LT") || all_examples.contains("0,NE"));
    }

    #[test]
    fn test_hover_cond_has_expected_detail_content() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "COND");
        let content = provider.hover_for_entity(&entity).unwrap();
        let all_details: String = content.details.join(" ");
        assert!(
            all_details.contains("COND=(0,NE)"),
            "COND hover should explain (0,NE) meaning"
        );
        assert!(
            all_details.contains("COND=(4,LT)"),
            "COND hover should explain (4,LT) meaning"
        );
        assert!(
            all_details.contains("skip") || all_details.contains("SKIP"),
            "COND hover should mention skip behavior"
        );
    }

    #[test]
    fn test_hover_parameter_unknown() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Parameter, "UNKNOWN");
        assert_no_hover(&provider, &entity);
    }

    // ── Program hover ──────────────────────────────────────

    #[test]
    fn test_hover_program_iefbr14() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Program, "IEFBR14");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Program);
        assert_eq!(content.title, "z/OS Utility: IEFBR14");
    }

    #[test]
    fn test_hover_program_idcams() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Program, "IDCAMS");
        assert_hover(&provider, &entity, HoverKind::Program, "z/OS Utility: IDCAMS");
    }

    #[test]
    fn test_hover_program_sort() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Program, "SORT");
        assert_hover(&provider, &entity, HoverKind::Program, "z/OS Utility: SORT");
    }

    #[test]
    fn test_hover_program_unknown() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::Program, "SOMEOTH");
        assert_no_hover(&provider, &entity);
    }

    // ── Symbolic hover ─────────────────────────────────────

    #[test]
    fn test_hover_symbolic_variable() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::SymbolicVariable, "&SYSUID");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::SymbolicVariable);
        assert!(content.title.contains("&SYSUID"));
    }

    #[test]
    fn test_hover_symbolic_temporary() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::SymbolicVariable, "&&TEMP");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::SymbolicVariable);
        assert!(content.title.contains("&&TEMP"));
    }

    // ── Semantic symbol hover ──────────────────────────────

    #[test]
    fn test_hover_job_name() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::JobName, "PAYROLL");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Job);
        assert_eq!(content.title, "Job: PAYROLL");
    }

    #[test]
    fn test_hover_step_name() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::StepName, "STEP01");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Step);
        assert_eq!(content.title, "Step: STEP01");
    }

    #[test]
    fn test_hover_dd_name() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::DdName, "SYSUT1");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::Dd);
        assert_eq!(content.title, "DD Name: SYSUT1");
    }

    // ── Symbolic names with special characters ─────────────

    #[test]
    fn test_hover_symbolic_with_special_chars() {
        let provider = HoverProvider::new();
        let entity = make_entity(SemanticEntity::SymbolicVariable, "&ENV$TEST");
        let content = provider.hover_for_entity(&entity).unwrap();
        assert_eq!(content.kind, HoverKind::SymbolicVariable);
        assert!(content.title.contains("&ENV$TEST"));
    }

    // ── Edge cases ─────────────────────────────────────────

    #[test]
    fn test_hover_content_builder() {
        let content = HoverContent::new(HoverKind::Keyword, "Test", "A test summary")
            .with_detail("Detail 1")
            .with_detail("Detail 2")
            .with_example("//TEST");
        assert_eq!(content.kind, HoverKind::Keyword);
        assert_eq!(content.title, "Test");
        assert_eq!(content.summary, "A test summary");
        assert_eq!(content.details.len(), 2);
        assert_eq!(content.examples.len(), 1);
    }

    #[test]
    fn test_hover_content_empty_details_and_examples() {
        let content = HoverContent::new(HoverKind::Program, "Test", "Summary");
        assert!(content.details.is_empty());
        assert!(content.examples.is_empty());
    }

    #[test]
    fn test_hover_provider_default() {
        let provider = HoverProvider::default();
        let entity = make_entity(SemanticEntity::Keyword, "JOB");
        assert!(provider.hover_for_entity(&entity).is_some());
    }

    #[test]
    fn test_hover_all_keywords_have_documentation() {
        let provider = HoverProvider::new();
        let keywords = ["JOB", "EXEC", "DD", "PROC", "PEND", "IF", "THEN", "ELSE", "ENDIF", "SET"];
        for kw in &keywords {
            let entity = make_entity(SemanticEntity::Keyword, kw);
            let result = provider.hover_for_entity(&entity);
            assert!(result.is_some(), "Missing hover docs for keyword {kw}");
        }
    }

    #[test]
    fn test_hover_all_parameters_have_documentation() {
        let provider = HoverProvider::new();
        let params = ["PGM", "DSN", "DISP", "SPACE", "UNIT", "SYSOUT", "MSGCLASS", "MSGLEVEL", "CLASS", "COND"];
        for p in &params {
            let entity = make_entity(SemanticEntity::Parameter, p);
            let result = provider.hover_for_entity(&entity);
            assert!(result.is_some(), "Missing hover docs for parameter {p}");
        }
    }

    #[test]
    fn test_hover_all_programs_have_documentation() {
        let provider = HoverProvider::new();
        let progs = ["IEFBR14", "IDCAMS", "SORT"];
        for p in &progs {
            let entity = make_entity(SemanticEntity::Program, p);
            let result = provider.hover_for_entity(&entity);
            assert!(result.is_some(), "Missing hover docs for program {p}");
        }
    }
}
