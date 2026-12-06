//! `weavon lint`: document checks (ADR 34 item 9).

use std::collections::BTreeSet;
use std::io::IsTerminal;
use weavon::ast::SortCold as _;

use weavon::lint::{
    LintOptions, is_known_rule, lint_document, parse_error_line_col, render_lint_sarif,
};
use weavon::{
    ByteSpan, Diagnostic, DiagnosticFormat, FileId, Result, Severity, SourceMap, WEAVON_VERSION,
    render_human, render_json,
};

use super::args::{Arg, Args};
use super::document::{
    LoadOptions, is_stdin, load_bytes, native_context, read_bytes, write_output,
};

const KNOWN: &str = "from diagnostics disable no-check-files fail-on help";

/// The lowest severity that gives exit code 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailOn {
    Error,
    Warning,
    Never,
}

impl FailOn {
    fn fails(self, diagnostic: &Diagnostic) -> bool {
        match self {
            FailOn::Error => diagnostic.severity == Severity::Error,
            FailOn::Warning => matches!(diagnostic.severity, Severity::Error | Severity::Warning),
            FailOn::Never => false,
        }
    }
}

#[inline(never)]
pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let mut args = Args::new("lint", KNOWN, arguments);
    let mut from = None;
    let mut format = DiagnosticFormat::Human;
    let mut disabled = BTreeSet::new();
    let mut check_files = true;
    let mut fail_on = FailOn::Warning;
    let mut inputs = Vec::new();
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Option(name, value) => match name.as_str() {
                "-f" | "--from" => from = Some(args.value(&name, value)?),
                "--diagnostics" => {
                    let value = args.value(&name, value)?;
                    format = DiagnosticFormat::parse(&value).ok_or_else(|| {
                        crate::opt_err_fmt(format_args!(
                            "weavon lint: unknown --diagnostics value '{value}'. The values are human, json and sarif."
                        ))
                    })?;
                }
                "--disable" => {
                    let rules = args.value(&name, value)?;
                    for rule in rules
                        .split(',')
                        .map(str::trim)
                        .filter(|rule| !rule.is_empty())
                    {
                        let code = rule.to_ascii_uppercase();
                        if !is_known_rule(&code) {
                            return Err(crate::opt_err_fmt(format_args!(
                                "weavon lint: unknown rule '{rule}' in --disable. Known rules are W001..W010."
                            )));
                        }
                        disabled.insert(code);
                    }
                }
                "--no-check-files" => {
                    args.flag(&name, value)?;
                    check_files = false;
                }
                "--fail-on" => {
                    let value = args.value(&name, value)?;
                    fail_on = match value.as_str() {
                        "error" => FailOn::Error,
                        "warning" => FailOn::Warning,
                        "never" => FailOn::Never,
                        _ => {
                            return Err(crate::opt_err_fmt(format_args!(
                                "weavon lint: unknown --fail-on value '{value}'. The values are error, warning and never."
                            )));
                        }
                    };
                }
                _ => return Err(args.unknown(&name)),
            },
            Arg::Positional(path) => inputs.push(path),
        }
    }
    if inputs.is_empty() {
        inputs.push("-".to_owned());
    }
    let mut sources = SourceMap::new();
    let mut findings = Vec::new();
    for input in &inputs {
        let mut context = native_context();
        // Suppress raw reader warnings (such as Duplicate identifier) on stderr
        // because lint emits structured diagnostics in human/json/sarif form.
        context.set_show_messages(false);
        // The readers record the source span of each node, so that each
        // finding has the exact range of its node.
        context.set_track_source_spans(true);
        let load_options = LoadOptions {
            from: from.clone(),
            ..LoadOptions::default()
        };
        let bytes = read_bytes(Some(input), &mut context)?;
        let file_name = if is_stdin(Some(input)) {
            ""
        } else {
            input.as_str()
        };
        match load_bytes(&bytes, file_name, &load_options, &mut context) {
            Ok(loaded) => {
                let options = LintOptions {
                    base_dir: parent_dir(input),
                    check_local_files: check_files,
                    known_citations: None,
                    disabled_rules: disabled.clone(),
                };
                let diagnostics =
                    lint_document(&loaded.doc, loaded.text.as_deref(), &options, &mut context);
                let file = loaded.text.as_ref().map(|text| {
                    let name = if input == "-" { "<stdin>" } else { input };
                    sources.add_file(name, text.as_str())
                });
                findings.extend(diagnostics.into_iter().map(|mut diagnostic| {
                    move_spans(&mut diagnostic, file);
                    diagnostic
                }));
            }
            Err(err @ weavon::Error::Parse(_)) => {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                let name = if input == "-" { "<stdin>" } else { input };
                let file = sources.add_file(name, &text);
                let message = err.to_string();
                let mut diagnostic = Diagnostic::error("E_PARSE", message.clone());
                if let Some(span) = span_from_error_message(&message, &text, file) {
                    diagnostic = diagnostic.with_span(span);
                }
                findings.push(diagnostic);
            }
            Err(err) => return Err(err),
        }
    }
    // Sort findings deterministically by (file, start byte / line+col, end byte, code).
    findings.sort_cold_by(|a, b| {
        let loc_a = a
            .primary
            .map(|span| (span.file.0, span.start, span.end))
            .unwrap_or((u32::MAX, u32::MAX, u32::MAX));
        let loc_b = b
            .primary
            .map(|span| (span.file.0, span.start, span.end))
            .unwrap_or((u32::MAX, u32::MAX, u32::MAX));
        loc_a
            .cmp(&loc_b)
            .then_with(|| a.code.as_str().cmp(b.code.as_str()))
    });
    let text = match format {
        DiagnosticFormat::Human => {
            render_human(&findings, &sources, std::io::stdout().is_terminal())
        }
        DiagnosticFormat::Json => render_json(&findings, &sources),
        DiagnosticFormat::Sarif => render_lint_sarif(&findings, &sources, WEAVON_VERSION),
    };
    write_output(None, text.as_bytes())?;
    Ok(i32::from(
        findings.iter().any(|finding| fail_on.fails(finding)),
    ))
}

/// Moves the spans of a diagnostic from the file of its own run to the
/// file of the combined map. A binary input has no file, so its spans go.
fn move_spans(diagnostic: &mut Diagnostic, file: Option<FileId>) {
    let place = |span: ByteSpan| file.map(|file| ByteSpan::new(file, span.start, span.end));
    diagnostic.primary = diagnostic.primary.and_then(place);
    diagnostic
        .secondary
        .retain_mut(|labeled| match place(labeled.span) {
            Some(span) => {
                labeled.span = span;
                true
            }
            None => false,
        });
}

fn span_from_error_message(message: &str, text: &str, file: FileId) -> Option<ByteSpan> {
    let (line, col) = parse_error_line_col(message)?;
    let target_line = line.saturating_sub(1) as usize;
    let target_col = col.saturating_sub(1) as usize;
    let mut offset = 0usize;
    for (idx, raw_line) in text.split_inclusive('\n').enumerate() {
        if idx == target_line {
            let line_body = raw_line.trim_end_matches(['\r', '\n']);
            let col_byte = line_body
                .char_indices()
                .nth(target_col)
                .map_or(line_body.len(), |(b, _)| b);
            let start = offset + col_byte;
            let end = line_body[col_byte..]
                .chars()
                .next()
                .map_or(start, |c| start + c.len_utf8());
            return Some(ByteSpan::new(
                file,
                u32::try_from(start).ok()?,
                u32::try_from(end).ok()?,
            ));
        }
        offset += raw_line.len();
    }
    let eof = u32::try_from(offset).ok()?;
    Some(ByteSpan::new(file, eof, eof))
}

fn parent_dir(input: &str) -> Option<String> {
    if input == "-" {
        return None;
    }
    Some(match input.rfind(['/', '\\']) {
        Some(0) => "/".to_owned(),
        Some(end) => input[..end].to_owned(),
        None => ".".to_owned(),
    })
}
