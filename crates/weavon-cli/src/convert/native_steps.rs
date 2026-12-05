//! The native steps of a conversion (ADR 34): transclusion, diagrams,
//! cross-references, citation lockfiles, the clean tree for a language
//! model and the structured diagnostics. Compat mode does not call them.

use std::collections::BTreeSet;
use std::io::{IsTerminal, Write};
use std::path::{Path, is_separator};
use std::sync::{Mutex, PoisonError};

use weavon::ast::Pandoc;
use weavon::cache::{DepDigest, PersistentCache};
use weavon::charts::{ChartOptions, expand_charts};
use weavon::citations_lock::{
    CitationLockOptions, DEFAULT_LOCKFILE, ResolveCitationsMode, resolve_document_citations,
};
use weavon::crossref::{CrossrefOptions, chapters_from_meta, resolve_crossrefs_with_cache};
use weavon::diagrams::{DiagramOptions, DiagramOutput, expand_diagrams_with_cache};
use weavon::include::{IncludeOptions, expand_includes};
use weavon::rag::{clean_ast_for_llm, resolve_relative_urls};
use weavon::{
    Context, Diagnostic, DiagnosticFormat, Error, Extension, LogMessage, ReaderOptions, Result,
    Severity, SourceMap, Verbosity, WEAVON_VERSION, render_human, render_json, render_sarif,
};

use crate::native::NativeSettings;
use crate::settings::Settings;

/// Runs the steps before the filters, in this order: `x_include`,
/// `x_diagrams` and `x_crossref` when the reader has the extension, then
/// the citation resolver of `--resolve-citations`. Thus `--citeproc` sees
/// the numbered cross-references and the resolved references.
#[expect(
    clippy::too_many_arguments,
    reason = "native expansion takes document, inputs, options, settings, optional persistent cache state, and context"
)]
pub(super) fn expand(
    doc: &mut Pandoc,
    inputs: &[String],
    reader_options: &ReaderOptions,
    writer: &str,
    settings: &Settings,
    already_expanded_include: bool,
    persistent_cache: Option<&PersistentCache>,
    build_dep_hash: Option<&str>,
    include_deps: &[DepDigest],
    context: &mut Context,
) -> Result<()> {
    let extensions = reader_options.extensions;
    if !already_expanded_include && extensions.contains(Extension::XInclude) {
        let include = IncludeOptions {
            source_file: inputs.first().filter(|input| *input != "-").cloned(),
            reader_options: reader_options.clone(),
            root: settings.native.include_root.clone(),
            allow_outside_root: settings.native.allow_include_outside,
            ..IncludeOptions::default()
        };
        expand_includes(doc, &include, context)?;
    }
    let diagram_output = if matches!(writer, "latex" | "beamer") {
        Some(DiagramOutput::MediaBagSvg)
    } else {
        DiagramOutput::for_writer(writer)
    };
    if extensions.contains(Extension::XDiagrams)
        && let Some(output) = diagram_output
    {
        let diagrams = DiagramOptions {
            output,
            cache_dir: settings.native.diagram_cache.clone(),
            ..DiagramOptions::default()
        };
        expand_diagrams_with_cache(doc, &diagrams, persistent_cache, context)?;
    }
    if extensions.contains(Extension::XCharts)
        && let Some(output) = diagram_output
    {
        let charts = ChartOptions {
            output,
            source_file: inputs.first().filter(|input| *input != "-").cloned(),
            root: settings.native.include_root.clone(),
            allow_outside_root: settings.native.allow_include_outside,
            ..ChartOptions::default()
        };
        expand_charts(doc, &charts, context)?;
    }
    if extensions.contains(Extension::XCrossref) {
        let crossref = CrossrefOptions {
            chapters: chapters_from_meta(&doc.meta),
            number_sections: settings.number_sections,
        };
        resolve_crossrefs_with_cache(
            doc,
            &crossref,
            persistent_cache,
            build_dep_hash,
            include_deps,
            context,
        )?;
    }
    if settings.native.resolve_citations != ResolveCitationsMode::Off {
        let citations = CitationLockOptions {
            mode: settings.native.resolve_citations,
            lockfile_path: settings
                .native
                .citations_lockfile
                .clone()
                .unwrap_or_else(|| DEFAULT_LOCKFILE.to_owned()),
        };
        resolve_document_citations(doc, &citations, context)?;
    }
    Ok(())
}

/// Aliases MediaBag SVG entries under their `--extract-media` rewritten paths
/// so `weavon-latex` still finds and rasterizes diagram SVGs after
/// `extract_media` rewrites image URLs in the AST.
pub(super) fn alias_extracted_latex_svgs(dir: &str, context: &mut Context) {
    let clean_dir = dir.trim_end_matches(is_separator);
    let aliases: Vec<(String, weavon::MediaItem)> = context
        .media
        .iter()
        .filter(|(key, item)| {
            item.mime_type
                .split(';')
                .next()
                .is_some_and(|m| m.trim().eq_ignore_ascii_case("image/svg+xml"))
                || key.to_ascii_lowercase().ends_with(".svg")
        })
        .map(|(key, item)| {
            let safe_key = weavon_archive::media::sanitize_media_path(key, &item.contents);
            let aliased = if clean_dir.is_empty() {
                format!("/{safe_key}")
            } else {
                format!("{clean_dir}/{safe_key}")
            };
            (
                aliased,
                weavon::MediaItem {
                    mime_type: item.mime_type.clone(),
                    contents: item.contents.clone(),
                },
            )
        })
        .collect();
    for (aliased, item) in aliases {
        if context.media.get(&aliased).is_none() {
            context.media.insert(aliased, item);
        }
    }
}

/// Writes companion diagram PNGs inserted into `context.media` by `weavon-latex`
/// to disk (relative to `--extract-media` or the `-o` output directory) so
/// emitted `\includegraphics{media/diagram-*.png}` paths do not dangle.
pub(super) fn write_latex_media_pngs(
    before_keys: &BTreeSet<String>,
    settings: &Settings,
    output: Option<&str>,
    context: &mut Context,
) -> Result<()> {
    let pngs: Vec<(String, Vec<u8>)> = context
        .media
        .iter()
        .filter(|(key, item)| {
            !before_keys.contains(key.as_str())
                && (item
                    .mime_type
                    .split(';')
                    .next()
                    .is_some_and(|m| m.trim().eq_ignore_ascii_case("image/png"))
                    || key.to_ascii_lowercase().ends_with(".png"))
        })
        .map(|(key, item)| (key.to_string(), item.contents.clone()))
        .collect();
    if pngs.is_empty() {
        return Ok(());
    }

    if let Some(dir) = &settings.extract_media {
        let clean_dir = dir.trim_end_matches(is_separator);
        let prefix = if clean_dir.is_empty() {
            "/".to_owned()
        } else {
            format!("{clean_dir}/")
        };
        for (key, bytes) in pngs {
            let rel_path = key
                .strip_prefix(&prefix)
                .or_else(|| key.strip_prefix("./"))
                .unwrap_or(key.as_str());
            context
                .host()
                .write_media_file(dir, rel_path, &bytes)
                .map_err(|err| super::write_error(&key, "withBinaryFile", &err))?;
        }
        return Ok(());
    }

    if let Some(out_path) = output
        && !settings.sandbox
    {
        let out_dir = Path::new(out_path)
            .parent()
            .and_then(|parent| {
                let text = parent.to_string_lossy();
                (!text.is_empty()).then(|| text.into_owned())
            })
            .unwrap_or_else(|| ".".to_owned());
        for (key, bytes) in pngs {
            let rel_path = key.strip_prefix("./").unwrap_or(key.as_str());
            context
                .host()
                .write_media_file(&out_dir, rel_path, &bytes)
                .map_err(|err| super::write_error(&key, "withBinaryFile", &err))?;
        }
    }
    Ok(())
}

/// Injects native CLI DOCX/PDF option values into document metadata so writers
/// and downstream filters observe them. Compat mode never calls this function.
pub(super) fn apply_native_metadata(doc: &mut Pandoc, native: &NativeSettings) {
    if native.docx_live_fields {
        doc.meta
            .insert("docx-live-fields", weavon::ast::MetaValue::MetaBool(true));
    }
    if let Some(preset) = &native.pdf_preset {
        doc.meta.insert(
            "pdf-preset",
            weavon::ast::MetaValue::MetaString(preset.as_str().into()),
        );
    }
    if let Some(standard) = &native.pdf_standard {
        doc.meta.insert(
            "pdf-standard",
            weavon::ast::MetaValue::MetaString(standard.as_str().into()),
        );
    }
    if let Some(fallback) = &native.pdf_fallback {
        doc.meta.insert(
            "pdf-fallback",
            weavon::ast::MetaValue::MetaString(fallback.as_str().into()),
        );
    }
    if let Some(watermark) = &native.pdf_watermark {
        doc.meta.insert(
            "pdf-watermark",
            weavon::ast::MetaValue::MetaString(watermark.as_str().into()),
        );
    }
    if let Some(bates) = &native.pdf_bates {
        doc.meta.insert(
            "pdf-bates",
            weavon::ast::MetaValue::MetaString(bates.as_str().into()),
        );
    }
}

/// Injects native CLI DOCX/PDF option values into writer template variables so
/// writers (`weavon-docx`, `weavon-pdf`) pick them up directly. Compat mode
/// never calls this function.
pub(super) fn apply_native_variables(
    variables: &mut weavon_templates::Context,
    native: &NativeSettings,
) {
    if native.docx_live_fields {
        variables.insert("docx-live-fields", weavon_templates::Val::Bool(true));
    }
    if let Some(preset) = &native.pdf_preset {
        variables.insert("pdf-preset", weavon_templates::Val::text(preset.as_str()));
    }
    if let Some(standard) = &native.pdf_standard {
        variables.insert(
            "pdf-standard",
            weavon_templates::Val::text(standard.as_str()),
        );
    }
    if let Some(fallback) = &native.pdf_fallback {
        variables.insert(
            "pdf-fallback",
            weavon_templates::Val::text(fallback.as_str()),
        );
    }
    if let Some(watermark) = &native.pdf_watermark {
        variables.insert(
            "pdf-watermark",
            weavon_templates::Val::text(watermark.as_str()),
        );
    }
    if let Some(bates) = &native.pdf_bates {
        variables.insert("pdf-bates", weavon_templates::Val::text(bates.as_str()));
    }
}

/// Cleans the tree for a language model (`--clean` or `-t llm-markdown`),
/// or resolves the relative URLs of `--base-url`.
pub(super) fn clean(doc: &mut Pandoc, native: &NativeSettings, writer: &str) {
    if native.clean || writer == "llm-markdown" {
        clean_ast_for_llm(doc, native.base_url.as_deref());
    } else if let Some(base) = &native.base_url {
        resolve_relative_urls(doc, base);
    }
}

/// The message of an error that a human-readable diagnostic already
/// showed, so that [`crate::exit_code`] does not write it again.
static SHOWN_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// Returns `true` when a diagnostic already showed the message of `error`.
/// The function clears the record.
pub(crate) fn take_shown(error: &Error) -> bool {
    let mut shown = SHOWN_ERROR.lock().unwrap_or_else(PoisonError::into_inner);
    shown
        .take()
        .is_some_and(|message| message == error.to_string())
}

/// Writes the structured diagnostics to standard error in the form of
/// `--diagnostics`. With no `--diagnostics`, a failed conversion writes its
/// diagnostics as text, and a conversion that succeeds writes its errors
/// and warnings as text unless `--quiet` is set. Thus a missing glyph
/// (`W_PDF_GLYPH_MISSING`) never shows only as `?` in the output.
pub(super) fn print_diagnostics(native: &NativeSettings, context: &Context, error: Option<&Error>) {
    let diagnostics = context.diagnostics();
    let format = match native.diagnostics {
        Some(format) => format,
        None => {
            let shown = shown_diagnostics(diagnostics, context.state.verbosity);
            if shown.is_empty() {
                return;
            }
            if let Some(error) = error
                && shown
                    .iter()
                    .any(|diagnostic| diagnostic.message == error.to_string())
            {
                *SHOWN_ERROR.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(error.to_string());
            }
            let text = render_human(
                &shown,
                context.source_map(),
                std::io::stderr().is_terminal(),
            );
            let _ = std::io::stderr().write_all(text.as_bytes());
            return;
        }
    };
    if format == DiagnosticFormat::Human {
        if let Some(error) = error
            && diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message == error.to_string())
        {
            *SHOWN_ERROR.lock().unwrap_or_else(PoisonError::into_inner) = Some(error.to_string());
        }
        let text = render_human(
            diagnostics,
            context.source_map(),
            std::io::stderr().is_terminal(),
        );
        let _ = std::io::stderr().write_all(text.as_bytes());
        return;
    }
    // One JSON document holds the log messages, the diagnostics and the
    // error, so standard error has no other text.
    let mut all: Vec<Diagnostic> = context
        .log()
        .iter()
        .filter(|message| message.level() <= context.state.verbosity)
        .map(log_diagnostic)
        .collect();
    all.extend(diagnostics.iter().cloned());
    if let Some(error) = error {
        if !diagnostics
            .iter()
            .any(|diagnostic| diagnostic.severity == Severity::Error)
        {
            all.push(error_diagnostic(error, None));
        }
        *SHOWN_ERROR.lock().unwrap_or_else(PoisonError::into_inner) = Some(error.to_string());
    }
    let text = render_machine(&all, context.source_map(), format);
    let _ = std::io::stderr().write_all(text.as_bytes());
}

/// The `--diagnostics` form of the conversion of `weavon FILE...`, when it
/// is `json` or `sarif`. [`crate::exit_code`] then writes an error that
/// comes before the conversion in this form.
static MACHINE_FORMAT: Mutex<Option<DiagnosticFormat>> = Mutex::new(None);

/// Records the `--diagnostics` form of a conversion. A form other than
/// `json` or `sarif` records nothing.
pub(crate) fn set_machine_format(format: Option<DiagnosticFormat>) {
    *MACHINE_FORMAT
        .lock()
        .unwrap_or_else(PoisonError::into_inner) =
        format.filter(|format| *format != DiagnosticFormat::Human);
}

/// Returns the form that [`set_machine_format`] recorded.
pub(crate) fn machine_format() -> Option<DiagnosticFormat> {
    *MACHINE_FORMAT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Returns an error as one JSON array or SARIF log with one result.
/// `help` is the hint of the error, if any.
pub(crate) fn render_error(
    error: &Error,
    help: Option<String>,
    format: DiagnosticFormat,
) -> String {
    render_machine(&[error_diagnostic(error, help)], &SourceMap::new(), format)
}

fn render_machine(
    diagnostics: &[Diagnostic],
    sources: &SourceMap,
    format: DiagnosticFormat,
) -> String {
    match format {
        DiagnosticFormat::Sarif => render_sarif(diagnostics, sources, WEAVON_VERSION),
        DiagnosticFormat::Json | DiagnosticFormat::Human => render_json(diagnostics, sources),
    }
}

/// Returns a log message as a diagnostic. The code comes from the message
/// type, for example `W_DUPLICATE_LINK_REFERENCE`.
fn log_diagnostic(message: &LogMessage) -> Diagnostic {
    let (prefix, severity) = match message.level() {
        Verbosity::Error => ("E", Severity::Error),
        Verbosity::Warning => ("W", Severity::Warning),
        Verbosity::Info => ("I", Severity::Info),
    };
    Diagnostic::new(
        variant_code(prefix, &format!("{message:?}")),
        severity,
        message.text().to_string(),
    )
}

/// Returns the error of a run as a diagnostic, for example `E_IO` for a
/// missing input file. A missing PDF program gets the hint of
/// [`crate::native::hints::PDF_ENGINE_HINT`] when `help` is `None`.
fn error_diagnostic(error: &Error, help: Option<String>) -> Diagnostic {
    let mut diagnostic =
        Diagnostic::error(variant_code("E", &format!("{error:?}")), error.to_string());
    diagnostic.help = help.or_else(|| {
        matches!(error, Error::PdfProgramNotFound(_))
            .then(|| crate::native::hints::PDF_ENGINE_HINT.to_owned())
    });
    diagnostic
}

/// Returns `PREFIX_NAME` for the debug text of an enumeration value, with
/// the variant name in upper snake case. For example, `E` and
/// `UnknownReader("x")` give `E_UNKNOWN_READER`.
fn variant_code(prefix: &str, debug: &str) -> String {
    let mut code = prefix.to_owned();
    for ch in debug.chars().take_while(char::is_ascii_alphanumeric) {
        if ch.is_ascii_uppercase() {
            code.push('_');
        }
        code.push(ch.to_ascii_uppercase());
    }
    code
}

/// Returns the diagnostics that a conversion without `--diagnostics` shows
/// at `verbosity`. Errors show at each verbosity; warnings do not show with
/// `--quiet`.
fn shown_diagnostics(diagnostics: &[Diagnostic], verbosity: Verbosity) -> Vec<Diagnostic> {
    diagnostics
        .iter()
        .filter(|diagnostic| match diagnostic.severity {
            Severity::Error => true,
            Severity::Warning => verbosity >= Verbosity::Warning,
            Severity::Info | Severity::Hint => false,
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_messages_and_errors_get_stable_codes() {
        assert_eq!(
            variant_code("E", "UnknownReader(\"x\")"),
            "E_UNKNOWN_READER"
        );
        assert_eq!(variant_code("E", "FailOnWarning"), "E_FAIL_ON_WARNING");
        let message =
            LogMessage::DuplicateLinkReference("[x]".into(), weavon::SourcePos::new("", 2, 1));
        let diagnostic = log_diagnostic(&message);
        assert_eq!(diagnostic.code, "W_DUPLICATE_LINK_REFERENCE");
        assert_eq!(diagnostic.severity, Severity::Warning);
        assert_eq!(diagnostic.message, message.text().to_string());
        let error = error_diagnostic(&Error::PdfProgramNotFound("'pdflatex'".into()), None);
        assert_eq!(error.code, "E_PDF_PROGRAM_NOT_FOUND");
        assert_eq!(
            error.help.as_deref(),
            Some(crate::native::hints::PDF_ENGINE_HINT)
        );
        let json = render_error(&Error::Io("x: gone".into()), None, DiagnosticFormat::Json);
        assert!(json.starts_with("[{\"code\":\"E_IO\""), "{json}");
    }

    #[test]
    fn quiet_keeps_errors_and_drops_warnings() {
        let diagnostics = [
            Diagnostic::error("E_TEST", "an error"),
            Diagnostic::warning("W_TEST", "a warning"),
        ];
        let codes = |verbosity| -> Vec<String> {
            shown_diagnostics(&diagnostics, verbosity)
                .into_iter()
                .map(|diagnostic| diagnostic.code)
                .collect()
        };
        assert_eq!(codes(Verbosity::Error), ["E_TEST"]);
        assert_eq!(codes(Verbosity::Warning), ["E_TEST", "W_TEST"]);
        assert_eq!(codes(Verbosity::Info), ["E_TEST", "W_TEST"]);
    }
}
