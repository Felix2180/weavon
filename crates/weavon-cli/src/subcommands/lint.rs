//! `weavon lint`: document checks (ADR 34 item 9).

use std::collections::BTreeSet;
use std::io::IsTerminal;

use weavon::lint::{LintOptions, lint_document};
use weavon::{
    ByteSpan, Diagnostic, DiagnosticFormat, Error, FileId, Result, Severity, SourceMap,
    WEAVON_VERSION, render_human, render_json, render_sarif,
};

use super::args::{Arg, Args};
use super::document::{LoadOptions, load, native_context, write_output};

pub(super) const USAGE: &str = "\
Usage: weavon lint [INPUT...] [OPTIONS]

Checks documents for heading order, alternative text, link text, duplicate
identifiers, broken anchors and files, table headers, cross-references and
YAML front matter. With no input, it reads standard input.

Options:
  -f, --from FORMAT          The input format.
      --diagnostics FORM     human, json or sarif (SARIF 2.1.0). The
                             default is human.
      --disable RULE,...     Skip rules, for example W003,W007.
      --no-check-files       Do not check that linked files exist.
      --fail-on LEVEL        error, warning or never. The default is warning.
  -h, --help                 Show this text.

The exit code is 1 when a finding has the --fail-on level or higher.
";

const KNOWN: &[&str] = &[
    "from",
    "diagnostics",
    "disable",
    "no-check-files",
    "fail-on",
    "help",
];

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
                        Error::Option(format!(
                            "weavon lint: unknown --diagnostics value '{value}'. The values are human, json and sarif."
                        ).into())
                    })?;
                }
                "--disable" => {
                    let rules = args.value(&name, value)?;
                    disabled.extend(
                        rules
                            .split(',')
                            .map(str::trim)
                            .filter(|rule| !rule.is_empty())
                            .map(str::to_ascii_uppercase),
                    );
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
                            return Err(Error::Option(format!(
                                "weavon lint: unknown --fail-on value '{value}'. The values are error, warning and never."
                            ).into()));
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
        // The readers record the source span of each node, so that each
        // finding has the exact range of its node.
        context.set_track_source_spans(true);
        let load_options = LoadOptions {
            from: from.clone(),
            ..LoadOptions::default()
        };
        let loaded = load(Some(input), &load_options, &mut context)?;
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
    // Sort findings deterministically by (file, start byte / line+col, end byte, code).
    findings.sort_by(|a, b| {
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
        DiagnosticFormat::Sarif => render_sarif(&findings, &sources, WEAVON_VERSION),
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
