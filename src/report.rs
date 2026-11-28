//! Output formatting: human-readable terminal reports and structured JSON.

use std::fmt::Write as _;

use serde::Serialize;

use crate::checker::{Diagnostic, Report, Severity};

/// Render the report as a clean, human-readable string.
pub fn render_human(report: &Report) -> String {
    let mut out = String::new();

    match &report.example {
        Some(example) => {
            let _ = writeln!(out, "envguard: checking {} against {}", report.env, example);
        }
        None => {
            let _ = writeln!(out, "envguard: checking {}", report.env);
        }
    }

    if report.diagnostics.is_empty() {
        let _ = writeln!(out, "OK: no issues found");
        return out;
    }

    for diagnostic in &report.diagnostics {
        let severity = match diagnostic.severity {
            Severity::Error => "ERROR",
            Severity::Warning => "WARN ",
        };
        let location = match diagnostic.line {
            Some(line) => format!("{}:{line}", diagnostic.file),
            None => diagnostic.file.clone(),
        };
        let _ = writeln!(out, "{severity}  {location}  {}", diagnostic.message);
    }

    let _ = writeln!(
        out,
        "Summary: {} error(s), {} warning(s)",
        report.errors, report.warnings
    );

    out
}

#[derive(Serialize)]
struct JsonReport<'a> {
    env: &'a str,
    example: Option<&'a str>,
    errors: usize,
    warnings: usize,
    diagnostics: &'a [Diagnostic],
}

/// Render the report as pretty-printed JSON.
///
/// Serializing these plain data structures cannot fail in practice; if it ever
/// does we fall back to an empty object rather than panicking.
pub fn render_json(report: &Report) -> String {
    let payload = JsonReport {
        env: &report.env,
        example: report.example.as_deref(),
        errors: report.errors,
        warnings: report.warnings,
        diagnostics: &report.diagnostics,
    };
    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::Rule;

    fn sample_report() -> Report {
        Report {
            env: ".env".to_string(),
            example: Some(".env.example".to_string()),
            diagnostics: vec![Diagnostic {
                severity: Severity::Error,
                rule: Rule::MissingKey,
                file: ".env.example".to_string(),
                line: Some(2),
                key: Some("B".to_string()),
                message: "missing key `B` (present in .env.example)".to_string(),
            }],
            errors: 1,
            warnings: 0,
        }
    }

    #[test]
    fn human_output_lists_diagnostics() {
        let rendered = render_human(&sample_report());
        assert!(rendered.contains("ERROR"));
        assert!(rendered.contains(".env.example:2"));
        assert!(rendered.contains("Summary: 1 error(s), 0 warning(s)"));
    }

    #[test]
    fn human_output_reports_clean_file() {
        let report = Report {
            env: ".env".to_string(),
            example: None,
            diagnostics: Vec::new(),
            errors: 0,
            warnings: 0,
        };
        let rendered = render_human(&report);
        assert!(rendered.contains("OK: no issues found"));
    }

    #[test]
    fn json_output_is_valid_and_complete() {
        let rendered = render_json(&sample_report());
        let value: serde_json::Value =
            serde_json::from_str(&rendered).expect("output should be valid JSON");
        assert_eq!(value["errors"], 1);
        assert_eq!(value["warnings"], 0);
        assert_eq!(value["diagnostics"][0]["rule"], "missing_key");
        assert_eq!(value["diagnostics"][0]["severity"], "error");
        assert_eq!(value["diagnostics"][0]["line"], 2);
    }
}
