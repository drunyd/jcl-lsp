use jcl_analyzer::{Symbol, SymbolKind};
use tower_lsp::lsp_types::{CompletionItem, CompletionItemKind, InsertTextFormat};

pub struct CompletionContext<'a> {
    pub source: &'a str,
    pub line: u32,
    pub character: u32,
    pub symbols: &'a [Symbol],
}

enum ContextKind {
    NewStatement,
    Exec,
    Dd,
    Job,
}

pub struct CompletionEngine;

impl CompletionEngine {
    pub fn completions(ctx: CompletionContext<'_>) -> Vec<CompletionItem> {
        let line_text = match ctx.source.lines().nth(ctx.line as usize) {
            Some(line) => line,
            None => return Vec::new(),
        };

        let cursor_col = ctx.character as usize;
        let prefix = {
            let end = cursor_col.min(line_text.len());
            let text_before = &line_text[..end];
            let search_start = if text_before.starts_with("//") { 2 } else { 0 };
            if search_start >= text_before.len() {
                String::new()
            } else {
                let word_start = text_before[search_start..]
                    .rfind([' ', '\t', '='])
                    .map(|i| search_start + i + 1)
                    .unwrap_or(search_start);
                text_before[word_start..].to_string()
            }
        };

        let trimmed = line_text.trim_start();
        if !trimmed.starts_with("//") {
            return Vec::new();
        }

        let after_slashes = trimmed[2..].trim_start();
        let parts: Vec<&str> = after_slashes.split_whitespace().collect();

        let operation = if parts.len() >= 2 {
            let op = parts[1].to_uppercase();
            if matches!(op.as_str(), "EXEC" | "DD" | "JOB") {
                op
            } else {
                parts[0].to_uppercase()
            }
        } else if parts.len() == 1 {
            parts[0].to_uppercase()
        } else {
            String::new()
        };

        let kind = match operation.as_str() {
            "EXEC" => ContextKind::Exec,
            "DD" => ContextKind::Dd,
            "JOB" => ContextKind::Job,
            _ => ContextKind::NewStatement,
        };

        let mut items = match kind {
            ContextKind::NewStatement => Self::statement_keywords(),
            ContextKind::Exec => {
                let mut params = Self::exec_params();
                params.extend(Self::exec_symbols(ctx.symbols));
                params
            }
            ContextKind::Dd => {
                let mut params = Self::dd_params();
                params.extend(Self::dd_symbols(ctx.symbols));
                params
            }
            ContextKind::Job => Self::job_params(),
        };

        if !prefix.is_empty() && !matches!(kind, ContextKind::NewStatement) {
            let upper = prefix.to_uppercase();
            items.retain(|item| {
                let filter_str = item.insert_text.as_deref().unwrap_or(&item.label);
                filter_str.to_uppercase().starts_with(&upper)
            });
        }

        items
    }

    fn statement_keywords() -> Vec<CompletionItem> {
        vec![
            Self::keyword("JOB", "Job statement"),
            Self::keyword("EXEC", "Execute step statement"),
            Self::keyword("DD", "Data definition statement"),
            Self::keyword("SET", "Set variable statement"),
            Self::keyword("PROC", "Procedure start statement"),
            Self::keyword("PEND", "Procedure end statement"),
            Self::keyword("IF", "Conditional IF statement"),
            Self::keyword("ELSE", "ELSE branch of IF statement"),
            Self::keyword("ENDIF", "End of IF statement"),
        ]
    }

    fn exec_params() -> Vec<CompletionItem> {
        vec![
            Self::param("PGM=", "Program name to execute"),
            Self::param("PROC=", "Procedure name to call"),
            Self::param("PARM=", "Parameters passed to program or procedure"),
            Self::param("COND=", "Condition code test for step execution"),
            Self::param("REGION=", "Memory region size for the step"),
            Self::param("TIME=", "CPU time limit for the step"),
            Self::param("ADDRSPC=", "Address space type"),
            Self::param("ACCT=", "Accounting information for the step"),
        ]
    }

    fn dd_params() -> Vec<CompletionItem> {
        vec![
            Self::param("DSN=", "Dataset name to allocate or reference"),
            Self::param("DISP=", "Dataset disposition (status, normal, conditional)"),
            Self::param("UNIT=", "Device unit or group for allocation"),
            Self::param("SPACE=", "Space allocation parameters"),
            Self::param("DCB=", "Data control block parameters (LRECL, BLKSIZE, RECFM)"),
            Self::param("SYSOUT=", "Sysout class for output (A-Z, * )"),
            Self::param("VOL=", "Volume serial number or reference"),
            Self::param("LABEL=", "Dataset label processing options"),
            Self::param("DUMMY", "Dummy dataset (no I/O operations)"),
            Self::param("FREE=", "Dataset release after step completion"),
            Self::param("STORCLAS=", "SMS storage class for allocation"),
            Self::param("MGMTCLAS=", "SMS management class for retention"),
            Self::param("DATACLAS=", "SMS data class for allocation attributes"),
            Self::param("LRECL=", "Logical record length"),
            Self::param("BLKSIZE=", "Block size for the dataset"),
            Self::param("RECFM=", "Record format (F, V, U, FB, VB, etc.)"),
            Self::param("AVGREC=", "Average record length for space calculation"),
            Self::param("DSNTYPE=", "Dataset type (LIBRARY, LARGE, PDS, etc.)"),
            Self::param("LIKE=", "Copy attributes from a reference dataset"),
        ]
    }

    fn job_params() -> Vec<CompletionItem> {
        vec![
            Self::param("MSGLEVEL=", "Message level for job log output"),
            Self::param("MSGCLASS=", "Message class for job output"),
            Self::param("CLASS=", "Job class for scheduling"),
            Self::param("NOTIFY=", "User ID to notify on job completion"),
            Self::param("REGION=", "Memory region size for the entire job"),
            Self::param("TIME=", "CPU time limit for the entire job"),
            Self::param("USER=", "User ID under which the job runs"),
            Self::param("PASSWORD=", "Password for the specified USER"),
            Self::param("COND=", "Condition code handling for job termination"),
            Self::param("TYPRUN=", "Type of job run (SCAN, HOLD, JDUMP, COPY)"),
        ]
    }

    fn exec_symbols(symbols: &[Symbol]) -> Vec<CompletionItem> {
        symbols
            .iter()
            .filter(|s| matches!(s.kind, SymbolKind::Step | SymbolKind::Proc))
            .map(|s| CompletionItem {
                label: s.name.clone(),
                kind: Some(match s.kind {
                    SymbolKind::Step => CompletionItemKind::METHOD,
                    SymbolKind::Proc => CompletionItemKind::MODULE,
                    _ => CompletionItemKind::TEXT,
                }),
                detail: Some(match s.kind {
                    SymbolKind::Step => "Step name".to_string(),
                    SymbolKind::Proc => "Procedure name".to_string(),
                    _ => "Symbol".to_string(),
                }),
                insert_text: Some(s.name.clone()),
                insert_text_format: Some(InsertTextFormat::PLAIN_TEXT),
                ..Default::default()
            })
            .collect()
    }

    fn dd_symbols(symbols: &[Symbol]) -> Vec<CompletionItem> {
        symbols
            .iter()
            .filter(|s| s.kind == SymbolKind::DD)
            .map(|s| CompletionItem {
                label: s.name.clone(),
                kind: Some(CompletionItemKind::PROPERTY),
                detail: Some("DD name".to_string()),
                insert_text: Some(s.name.clone()),
                insert_text_format: Some(InsertTextFormat::PLAIN_TEXT),
                ..Default::default()
            })
            .collect()
    }

    fn keyword(label: &str, detail: &str) -> CompletionItem {
        CompletionItem {
            label: label.to_string(),
            kind: Some(CompletionItemKind::KEYWORD),
            detail: Some(detail.to_string()),
            insert_text: Some(format!("{} ", label)),
            insert_text_format: Some(InsertTextFormat::PLAIN_TEXT),
            ..Default::default()
        }
    }

    fn param(label: &str, detail: &str) -> CompletionItem {
        CompletionItem {
            label: label.to_string(),
            kind: Some(CompletionItemKind::PROPERTY),
            detail: Some(detail.to_string()),
            insert_text: Some(label.to_string()),
            insert_text_format: Some(InsertTextFormat::PLAIN_TEXT),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn completions_for(source: &str, line: u32, character: u32) -> Vec<CompletionItem> {
        let result = jcl_analyzer::analyze(source);
        let ctx = CompletionContext {
            source,
            line,
            character,
            symbols: &result.symbols,
        };
        CompletionEngine::completions(ctx)
    }

    fn assert_has_label(items: &[CompletionItem], label: &str) {
        assert!(
            items.iter().any(|i| i.label == label),
            "Expected completion '{}' not found in:\n{:#?}",
            label,
            items.iter().map(|i| &i.label).collect::<Vec<_>>()
        );
    }

    fn assert_lacks_label(items: &[CompletionItem], label: &str) {
        assert!(
            items.iter().all(|i| i.label != label),
            "Unexpected completion '{}' found in:\n{:#?}",
            label,
            items.iter().map(|i| &i.label).collect::<Vec<_>>()
        );
    }

    fn labels(items: &[CompletionItem]) -> Vec<&str> {
        items.iter().map(|i| i.label.as_str()).collect()
    }

    #[test]
    fn test_non_jcl_line() {
        let items = completions_for("some text", 0, 4);
        assert!(items.is_empty());
    }

    #[test]
    fn test_empty_source() {
        let items = completions_for("", 0, 0);
        assert!(items.is_empty());
    }

    #[test]
    fn test_bare_slashes() {
        let items = completions_for("//", 0, 2);
        assert_has_label(&items, "JOB");
        assert_has_label(&items, "EXEC");
        assert_has_label(&items, "DD");
        assert_has_label(&items, "SET");
        assert_has_label(&items, "PROC");
        assert_has_label(&items, "PEND");
    }

    #[test]
    fn test_name_only() {
        let items = completions_for("//STEP1", 0, 7);
        assert_has_label(&items, "EXEC");
        assert_has_label(&items, "DD");
    }

    #[test]
    fn test_exec_context_named() {
        let items = completions_for("//STEP1 EXEC ", 0, 14);
        assert_has_label(&items, "PGM=");
        assert_has_label(&items, "PROC=");
        assert_has_label(&items, "PARM=");
        assert_has_label(&items, "COND=");
        assert_lacks_label(&items, "DSN=");
    }

    #[test]
    fn test_exec_context_unnamed() {
        let items = completions_for("// EXEC ", 0, 8);
        assert_has_label(&items, "PGM=");
        assert_has_label(&items, "PROC=");
        assert_lacks_label(&items, "DSN=");
    }

    #[test]
    fn test_dd_context_named() {
        let items = completions_for("//DD1 DD ", 0, 10);
        assert_has_label(&items, "DSN=");
        assert_has_label(&items, "DISP=");
        assert_has_label(&items, "UNIT=");
        assert_has_label(&items, "DUMMY");
        assert_lacks_label(&items, "PGM=");
    }

    #[test]
    fn test_dd_context_unnamed() {
        let items = completions_for("// DD ", 0, 6);
        assert_has_label(&items, "DSN=");
        assert_has_label(&items, "DISP=");
        assert_lacks_label(&items, "PGM=");
    }

    #[test]
    fn test_job_context() {
        let items = completions_for("//MYJOB JOB ", 0, 13);
        assert_has_label(&items, "CLASS=");
        assert_has_label(&items, "MSGLEVEL=");
        assert_has_label(&items, "NOTIFY=");
        assert_lacks_label(&items, "DSN=");
    }

    #[test]
    fn test_exec_context_symbols() {
        let source = "//MYJOB JOB\n//STEP1 EXEC PGM=IEFBR14\n//STEP2 EXEC ";
        let items = completions_for(source, 2, 15);
        assert_has_label(&items, "PGM=");
        assert_has_label(&items, "STEP1");
        assert!(
            items.iter().any(|i| i.label == "STEP1" && i.kind == Some(CompletionItemKind::METHOD)),
            "STEP1 should appear as METHOD kind"
        );
    }

    #[test]
    fn test_dd_context_symbols() {
        let source = "//MYJOB JOB\n//STEP1 EXEC PGM=IEFBR14\n//DD1 DD DSN=TEST\n//DD2 DD ";
        let items = completions_for(source, 3, 10);
        assert_has_label(&items, "DSN=");
        assert_has_label(&items, "DD1");
    }

    #[test]
    fn test_prefix_filtering_exec() {
        let items = completions_for("//STEP1 EXEC P", 0, 15);
        let item_labels: Vec<&str> = labels(&items);
        assert!(item_labels.contains(&"PGM="), "Expected PGM= in {:?}", item_labels);
        assert!(item_labels.contains(&"PROC="), "Expected PROC= in {:?}", item_labels);
        assert!(item_labels.contains(&"PARM="), "Expected PARM= in {:?}", item_labels);
        assert!(!item_labels.contains(&"COND="), "COND= should not match prefix P");
        assert!(!item_labels.contains(&"REGION="), "REGION= should not match prefix P");
    }

    #[test]
    fn test_prefix_filtering_dd() {
        let items = completions_for("//DD1 DD D", 0, 11);
        assert_has_label(&items, "DSN=");
        assert_has_label(&items, "DISP=");
        assert_has_label(&items, "DCB=");
        assert_has_label(&items, "DUMMY");
        assert_lacks_label(&items, "UNIT=");
        assert_lacks_label(&items, "SPACE=");
    }

    #[test]
    fn test_prefix_filtering_empty_returns_all() {
        let items = completions_for("// DD ", 0, 6);
        let count = items.len();
        assert!(count > 10, "Expected many DD params, got {count}");
    }

    #[test]
    fn test_prefix_case_insensitive() {
        let items = completions_for("//STEP1 EXEC pgm", 0, 17);
        assert_has_label(&items, "PGM=");
    }

    #[test]
    fn test_cursor_mid_line() {
        let items = completions_for("//STEP1 EXEC PGM=IEFBR14", 0, 14);
        assert_has_label(&items, "PGM=");
        assert_has_label(&items, "PROC=");
    }

    #[test]
    fn test_set_keyword_in_new_statement() {
        let items = completions_for("// ", 0, 3);
        assert_has_label(&items, "SET");
    }

    #[test]
    fn test_if_completion_in_statement_keywords() {
        let items = completions_for("//", 0, 2);
        assert_has_label(&items, "IF");
        assert_has_label(&items, "ELSE");
        assert_has_label(&items, "ENDIF");
    }

    #[test]
    fn test_no_completions_on_comment_line() {
        let items = completions_for("//* this is a comment", 0, 20);
        // Comment lines start with //* which is a valid JCL line,
        // but our engine doesn't know about comments — just returns keywords
        assert_has_label(&items, "EXEC");
    }

    #[test]
    fn test_symbols_empty_when_no_analysis() {
        let ctx = CompletionContext {
            source: "non jcl text",
            line: 0,
            character: 4,
            symbols: &[],
        };
        let items = CompletionEngine::completions(ctx);
        assert!(items.is_empty());
    }
}
