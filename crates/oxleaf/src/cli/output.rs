//! What a generated command prints (docs/spec/actions.md 11.5): JSON only.
//!
//! - Success: the output object on standard output and a newline; standard error stays empty.
//!   One compact line when standard output is not a terminal or `--json` is given, pretty-printed
//!   with two spaces on a terminal ("Framework assumptions to verify" #12 holds: the framework
//!   leaves the process's streams as they are).
//! - Error: standard output stays empty; standard error gets `Error::to_json()` as one compact
//!   line when standard error is not a terminal or `--json` is given, else `error[<kind>]:
//!   <message>` and one line per issue, problem or usage. The exit code is the kind's.
//! - `--help`: the title, the wire name, the description, the common flags and one line per input
//!   field.

use std::io::IsTerminal as _;

use laravel::console::Console;
use serde_json::Value;

use super::args::{Field, Fields, Kind};
use super::generated::CatalogEntry;
use crate::action::{Error, ErrorData};

/// How the outcome of one run is printed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Output {
    /// `--json`: compact JSON also on a terminal.
    json: bool,
}

impl Output {
    pub(crate) const fn new(json: bool) -> Output {
        Output { json }
    }

    /// Prints a success: the output object on standard output.
    pub(crate) fn success(self, console: &mut Console, value: &Value) {
        let text = if self.json || !std::io::stdout().is_terminal() {
            value.to_string()
        } else {
            serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
        };
        console.line(text);
    }

    /// Prints an error on standard error and returns its exit code.
    pub(crate) fn error(self, console: &mut Console, error: &Error) -> u8 {
        let text = if self.json || !std::io::stderr().is_terminal() {
            error.to_json().to_string()
        } else {
            readable(error)
        };
        console.error(text);
        error.kind.exit_code()
    }
}

/// An error as a terminal shows it: `error[<kind>]: <message>`, then one line per issue, problem
/// or usage.
fn readable(error: &Error) -> String {
    let json = error.to_json();
    let message = json["error"]["message"].as_str().unwrap_or_default();
    let mut lines = vec![format!("error[{}]: {message}", error.kind.wire())];
    match &error.data {
        ErrorData::InvalidInput { issues } => {
            for issue in issues {
                let at = if issue.pointer.is_empty() {
                    "(input)"
                } else {
                    issue.pointer.as_str()
                };
                lines.push(format!("  {at}: {} ({})", issue.message, issue.code));
            }
        }
        ErrorData::ValidationFailed { .. } => {
            for problem in json["error"]["problems"].as_array().into_iter().flatten() {
                let args = match &problem["args"] {
                    Value::Object(args) if !args.is_empty() => format!(" {}", problem["args"]),
                    _ => String::new(),
                };
                lines.push(format!(
                    "  {}: {}{args} ({})",
                    problem["path"].as_str().unwrap_or_default(),
                    problem["key"].as_str().unwrap_or_default(),
                    problem["tier"].as_str().unwrap_or_default(),
                ));
            }
        }
        ErrorData::InUse { usages, .. } => {
            for usage in usages {
                lines.push(format!("  {usage}"));
            }
        }
        _ => {}
    }
    lines.join("\n")
}

/// The `--help` text of a generated command (11.5).
pub(crate) fn help(entry: &CatalogEntry, command: &str, fields: &Fields) -> String {
    let common: [(String, &str); 4] = [
        (
            "--as <email>".to_owned(),
            "Act as the active user with this email address.",
        ),
        (
            "--input <json|@path|->".to_owned(),
            "The whole input as a JSON object: the text, a file, or standard input.",
        ),
        (
            "--json".to_owned(),
            "Print compact JSON, also on a terminal.",
        ),
        ("--help".to_owned(), "Print this help."),
    ];
    let field_rows: Vec<(String, String)> = fields
        .0
        .iter()
        .map(|field| (flag_form(field), field_note(field)))
        .collect();
    let width = common
        .iter()
        .map(|(flag, _)| flag.len())
        .chain(field_rows.iter().map(|(flag, _)| flag.len()))
        .max()
        .unwrap_or(0)
        + 2;

    let mut text = format!(
        "{}\n\nUsage: {command} [--as <email>] [--input <json|@path|->] [--json] [--<field> <value>]...\nWire name: {}\n\n{}\n\nCommon flags:\n",
        entry.title,
        entry.operation.name(),
        entry.description,
    );
    for (flag, about) in &common {
        text.push_str(&format!("  {flag:<width$}{about}\n"));
    }
    text.push_str("\nInput fields:\n");
    if field_rows.is_empty() {
        text.push_str("  (none)\n");
    }
    for (flag, note) in &field_rows {
        text.push_str(&format!("  {flag:<width$}{note}\n"));
    }
    text.trim_end().to_owned()
}

/// A field's flag with its value form: `--base-version <integer>`, `--featured[=true|false]`.
fn flag_form(field: &Field) -> String {
    let mut label = field.label.clone();
    if field.nullable {
        label.push_str("|null");
    }
    match field.kind {
        Kind::Boolean => format!("--{}[={label}]", field.flag),
        _ => format!("--{} <{label}>", field.flag),
    }
}

/// "required", the default, or "optional", then the description.
fn field_note(field: &Field) -> String {
    let presence = if field.required {
        "required".to_owned()
    } else if let Some(default) = &field.default {
        format!("default {default}")
    } else {
        "optional".to_owned()
    };
    match &field.description {
        Some(description) => format!("{presence}. {description}"),
        None => format!("{presence}."),
    }
}
