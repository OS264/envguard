//! Core validation logic for `.env` files.
//!
//! The checker parses one or two dotenv files and produces a list of
//! [`Diagnostic`]s describing configuration problems. Parsing never panics and
//! never uses `unwrap`; all I/O failures are surfaced through [`CheckError`].

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use serde::Serialize;
use thiserror::Error;

/// How serious a diagnostic is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// The rule that produced a diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    MissingKey,
    ExtraKey,
    DuplicateKey,
    EmptyValue,
    PlaceholderValue,
    InvalidSyntax,
}

/// A single problem found while checking the files.
#[derive(Debug, Clone, Serialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub rule: Rule,
    pub file: String,
    pub line: Option<usize>,
    pub key: Option<String>,
    pub message: String,
}

/// Errors that prevent the check from running at all (as opposed to
/// diagnostics, which are problems *inside* the files).
#[derive(Debug, Error)]
pub enum CheckError {
    #[error("failed to read {path}: {source}")]
    Read {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

/// The result of a check: every diagnostic plus a quick summary.
#[derive(Debug, Clone)]
pub struct Report {
    pub env: String,
    pub example: Option<String>,
    pub diagnostics: Vec<Diagnostic>,
    pub errors: usize,
    pub warnings: usize,
}

impl Report {
    /// Whether any error-severity diagnostic was produced.
    pub fn has_errors(&self) -> bool {
        self.errors > 0
    }
}

/// A successfully parsed `KEY=value` assignment.
#[derive(Debug, Clone)]
struct Entry {
    line: usize,
    key: String,
    value: String,
}

/// Check `env` and, optionally, compare it against `example`.
///
/// When `example` is `None` only the single `env` file is validated.
pub fn check(env: &Path, example: Option<&Path>) -> Result<Report, CheckError> {
    let env_file = env.to_string_lossy().into_owned();
    let env_content = read(env, &env_file)?;

    let mut diagnostics = Vec::new();
    let env_entries = parse(&env_content, &env_file, &mut diagnostics);
    check_values(&env_entries, &env_file, &mut diagnostics);

    let mut example_file = None;
    if let Some(example) = example {
        let name = example.to_string_lossy().into_owned();
        let content = read(example, &name)?;
        let example_entries = parse(&content, &name, &mut diagnostics);
        compare(
            &env_entries,
            &example_entries,
            &env_file,
            &name,
            &mut diagnostics,
        );
        example_file = Some(name);
    }

    sort_diagnostics(&mut diagnostics);

    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();

    Ok(Report {
        env: env_file,
        example: example_file,
        diagnostics,
        errors,
        warnings,
    })
}

fn read(path: &Path, display: &str) -> Result<String, CheckError> {
    fs::read_to_string(path).map_err(|source| CheckError::Read {
        path: display.to_string(),
        source,
    })
}

/// Parse dotenv `content`, pushing syntax/duplicate diagnostics as they are
/// found and returning the successfully parsed entries.
fn parse(content: &str, file: &str, diagnostics: &mut Vec<Diagnostic>) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut first_seen: HashMap<String, usize> = HashMap::new();

    for (index, raw) in content.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();

        // Skip blank lines and full-line comments.
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let Some(eq) = raw.find('=') else {
            diagnostics.push(syntax(file, line, None, "missing `=` in assignment"));
            continue;
        };

        let key = raw[..eq].trim();
        let raw_value = raw[eq + 1..].trim();

        if !is_valid_key(key) {
            let shown = if key.is_empty() {
                "<empty>".to_string()
            } else {
                key.to_string()
            };
            diagnostics.push(syntax(
                file,
                line,
                Some(key),
                &format!("invalid key `{shown}` (allowed characters: A-Z, 0-9, _)"),
            ));
            continue;
        }

        let (value, quoted) = split_value(raw_value);

        if !quoted {
            if value.contains(' ') || value.contains('\t') {
                diagnostics.push(syntax(
                    file,
                    line,
                    Some(key),
                    "unquoted value contains whitespace; wrap it in quotes",
                ));
            }
            if has_unescaped_hash(&value) {
                diagnostics.push(syntax(
                    file,
                    line,
                    Some(key),
                    "unquoted value contains an unescaped `#`",
                ));
            }
        }

        if let Some(&first) = first_seen.get(key) {
            diagnostics.push(Diagnostic {
                severity: Severity::Error,
                rule: Rule::DuplicateKey,
                file: file.to_string(),
                line: Some(line),
                key: Some(key.to_string()),
                message: format!("duplicate key `{key}` (first defined on line {first})"),
            });
        } else {
            first_seen.insert(key.to_string(), line);
        }

        entries.push(Entry {
            line,
            key: key.to_string(),
            value,
        });
    }

    entries
}

/// Flag empty and placeholder values for the real config file.
fn check_values(entries: &[Entry], file: &str, diagnostics: &mut Vec<Diagnostic>) {
    for entry in entries {
        if entry.value.is_empty() {
            diagnostics.push(Diagnostic {
                severity: Severity::Error,
                rule: Rule::EmptyValue,
                file: file.to_string(),
                line: Some(entry.line),
                key: Some(entry.key.clone()),
                message: format!("key `{}` has an empty value", entry.key),
            });
        } else if is_placeholder(&entry.value) {
            diagnostics.push(Diagnostic {
                severity: Severity::Error,
                rule: Rule::PlaceholderValue,
                file: file.to_string(),
                line: Some(entry.line),
                key: Some(entry.key.clone()),
                message: format!(
                    "key `{}` still has a placeholder value `{}`",
                    entry.key, entry.value
                ),
            });
        }
    }
}

/// Compare parsed `env` entries against `example` entries.
fn compare(
    env_entries: &[Entry],
    example_entries: &[Entry],
    env_file: &str,
    example_file: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut env_lines: HashMap<&str, usize> = HashMap::new();
    for entry in env_entries {
        env_lines.entry(entry.key.as_str()).or_insert(entry.line);
    }
    let mut example_lines: HashMap<&str, usize> = HashMap::new();
    for entry in example_entries {
        example_lines
            .entry(entry.key.as_str())
            .or_insert(entry.line);
    }

    for (key, line) in &example_lines {
        if !env_lines.contains_key(key) {
            diagnostics.push(Diagnostic {
                severity: Severity::Error,
                rule: Rule::MissingKey,
                file: example_file.to_string(),
                line: Some(*line),
                key: Some((*key).to_string()),
                message: format!("missing key `{key}` (present in {example_file})"),
            });
        }
    }

    for (key, line) in &env_lines {
        if !example_lines.contains_key(key) {
            diagnostics.push(Diagnostic {
                severity: Severity::Warning,
                rule: Rule::ExtraKey,
                file: env_file.to_string(),
                line: Some(*line),
                key: Some((*key).to_string()),
                message: format!("extra key `{key}` not documented in {example_file}"),
            });
        }
    }
}

fn sort_diagnostics(diagnostics: &mut [Diagnostic]) {
    diagnostics.sort_by(|a, b| {
        a.file
            .cmp(&b.file)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| severity_rank(a.severity).cmp(&severity_rank(b.severity)))
    });
}

fn severity_rank(severity: Severity) -> u8 {
    match severity {
        Severity::Error => 0,
        Severity::Warning => 1,
    }
}

fn syntax(file: &str, line: usize, key: Option<&str>, message: &str) -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        rule: Rule::InvalidSyntax,
        file: file.to_string(),
        line: Some(line),
        key: key.map(str::to_string),
        message: message.to_string(),
    }
}

/// A valid key is non-empty and made up only of `A-Z`, `0-9` and `_`.
fn is_valid_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// Split a raw value into its logical value and whether it was quoted.
///
/// A value wrapped in matching single or double quotes is unquoted; the
/// surrounding quotes are stripped. Quoted values may contain `=`, `#` and
/// spaces without further checks.
fn split_value(raw: &str) -> (String, bool) {
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        let matches = (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'');
        if matches {
            // The boundary bytes are ASCII quotes, so these are char boundaries.
            return (raw[1..raw.len() - 1].to_string(), true);
        }
    }
    (raw.to_string(), false)
}

/// Whether an unquoted value contains a `#` that is not backslash-escaped.
fn has_unescaped_hash(value: &str) -> bool {
    let mut previous = '\0';
    for ch in value.chars() {
        if ch == '#' && previous != '\\' {
            return true;
        }
        previous = ch;
    }
    false
}

/// Whether a value is a well-known placeholder that still needs replacing.
fn is_placeholder(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if matches!(lower.as_str(), "changeme" | "todo" | "your_api_key") {
        return true;
    }
    value.len() >= 2 && value.starts_with('<') && value.ends_with('>')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(content: &str) -> (Vec<Entry>, Vec<Diagnostic>) {
        let mut diagnostics = Vec::new();
        let entries = parse(content, ".env", &mut diagnostics);
        (entries, diagnostics)
    }

    fn rules(diagnostics: &[Diagnostic]) -> Vec<Rule> {
        diagnostics.iter().map(|d| d.rule).collect()
    }

    #[test]
    fn ignores_blank_lines_and_comments() {
        let (entries, diagnostics) = parse_str("\n# a comment\n   \nFOO=bar\n# trailing comment\n");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].key, "FOO");
        assert_eq!(entries[0].value, "bar");
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn parses_simple_assignment() {
        let (entries, diagnostics) = parse_str("PORT=8080\n");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].value, "8080");
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn splits_only_on_first_equals() {
        let (entries, diagnostics) = parse_str("DSN=postgres://u:p@h/db?x=1\n");
        assert_eq!(entries[0].key, "DSN");
        assert_eq!(entries[0].value, "postgres://u:p@h/db?x=1");
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn detects_duplicate_keys() {
        let (_, diagnostics) = parse_str("FOO=1\nBAR=2\nFOO=3\n");
        assert_eq!(rules(&diagnostics), vec![Rule::DuplicateKey]);
        let message = &diagnostics[0].message;
        assert!(message.contains("line 1"), "message was: {message}");
    }

    #[test]
    fn detects_missing_equals() {
        let (_, diagnostics) = parse_str("JUSTAKEY\n");
        assert_eq!(rules(&diagnostics), vec![Rule::InvalidSyntax]);
        assert!(diagnostics[0].message.contains("missing `=`"));
    }

    #[test]
    fn detects_invalid_key_characters() {
        for line in ["lower=1", "WITH-DASH=1", "WITH SPACE=1", "=1"] {
            let (_, diagnostics) = parse_str(line);
            assert_eq!(
                rules(&diagnostics),
                vec![Rule::InvalidSyntax],
                "line {line:?} should be invalid"
            );
        }
    }

    #[test]
    fn accepts_valid_key_characters() {
        for line in ["A=1", "A1_B2=1", "_=1", "A_1=1"] {
            let (entries, diagnostics) = parse_str(line);
            assert_eq!(entries.len(), 1, "line {line:?} should parse");
            assert!(diagnostics.is_empty(), "line {line:?} should be clean");
        }
    }

    #[test]
    fn detects_unquoted_whitespace() {
        let (_, diagnostics) = parse_str("GREETING=hello world\n");
        assert_eq!(rules(&diagnostics), vec![Rule::InvalidSyntax]);
        assert!(diagnostics[0].message.contains("whitespace"));
    }

    #[test]
    fn detects_unescaped_hash() {
        let (_, diagnostics) = parse_str("COLOR=red#blue\n");
        assert_eq!(rules(&diagnostics), vec![Rule::InvalidSyntax]);
        assert!(diagnostics[0].message.contains("unescaped `#`"));
    }

    #[test]
    fn allows_escaped_hash() {
        let (entries, diagnostics) = parse_str("COLOR=red\\#blue\n");
        assert_eq!(entries[0].value, "red\\#blue");
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn allows_quoted_spaces_and_hash() {
        let (entries, diagnostics) = parse_str("GREETING=\"hello world\"\nCOLOR='red # blue'\n");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].value, "hello world");
        assert_eq!(entries[1].value, "red # blue");
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn allows_quoted_value_containing_equals() {
        let (entries, diagnostics) = parse_str("URL=\"http://x/?a=b\"\n");
        assert_eq!(entries[0].value, "http://x/?a=b");
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn detects_empty_values() {
        let (entries, mut diagnostics) = parse_str("A=\nB=\"\"\n");
        assert_eq!(entries.len(), 2);
        check_values(&entries, ".env", &mut diagnostics);
        assert_eq!(
            diagnostics
                .iter()
                .filter(|d| d.rule == Rule::EmptyValue)
                .count(),
            2
        );
    }

    #[test]
    fn detects_placeholder_values() {
        let values = ["changeme", "TODO", "your_api_key", "<insert-key>"];
        for value in values {
            let (entries, mut diagnostics) = parse_str(&format!("KEY={value}\n"));
            check_values(&entries, ".env", &mut diagnostics);
            assert_eq!(
                rules(&diagnostics),
                vec![Rule::PlaceholderValue],
                "value {value:?} should be a placeholder"
            );
        }
    }

    #[test]
    fn placeholder_detection_is_case_insensitive() {
        for value in ["ChangeMe", "todo", "Your_API_Key"] {
            assert!(is_placeholder(value), "{value:?} should be a placeholder");
        }
    }

    #[test]
    fn real_values_are_not_placeholders() {
        for value in ["production", "sk-abc123", "<not closed", "a>b"] {
            assert!(!is_placeholder(value), "{value:?} should be a real value");
        }
    }

    #[test]
    fn compare_reports_missing_and_extra_keys() {
        let env_entries = parse("A=1\nEXTRA=2\n", ".env", &mut Vec::new());
        let example_entries = parse("A=1\nB=2\n", ".env.example", &mut Vec::new());

        let mut diagnostics = Vec::new();
        compare(
            &env_entries,
            &example_entries,
            ".env",
            ".env.example",
            &mut diagnostics,
        );

        let missing: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.rule == Rule::MissingKey)
            .collect();
        let extra: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.rule == Rule::ExtraKey)
            .collect();

        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].key.as_deref(), Some("B"));
        assert_eq!(missing[0].severity, Severity::Error);

        assert_eq!(extra.len(), 1);
        assert_eq!(extra[0].key.as_deref(), Some("EXTRA"));
        assert_eq!(extra[0].severity, Severity::Warning);
    }

    #[test]
    fn check_does_not_flag_example_placeholders() {
        // End-to-end: the example file legitimately contains placeholders, so
        // `check` must only run placeholder detection against the real env file.
        let dir = std::env::temp_dir().join(format!("envguard_example_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let env_path = dir.join(".env");
        let example_path = dir.join(".env.example");
        std::fs::write(&env_path, "API_KEY=real-key\n").expect("write env");
        std::fs::write(&example_path, "API_KEY=your_api_key\n").expect("write example");

        let report = check(&env_path, Some(&example_path)).expect("check should succeed");
        assert!(
            report
                .diagnostics
                .iter()
                .all(|d| d.rule != Rule::PlaceholderValue),
            "example placeholders must not be flagged: {:?}",
            report.diagnostics
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
