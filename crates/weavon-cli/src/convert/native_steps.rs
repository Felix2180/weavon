//! The native steps of a conversion (ADR 34): transclusion, diagrams,
//! cross-references, citation lockfiles, the clean tree for a language
//! model and the structured diagnostics. Compat mode does not call them.

use std::io::{IsTerminal, Write};
use std::sync::{Mutex, PoisonError};

use weavon::ast::Pandoc;
use weavon::citations_lock::{
    CitationLockOptions, DEFAULT_LOCKFILE, ResolveCitationsMode, resolve_document_citations,
};
use weavon::crossref::{CrossrefOptions, chapters_from_meta, resolve_crossrefs};
use weavon::diagrams::{DiagramOptions, DiagramOutput, expand_diagrams};
use weavon::include::{IncludeOptions, expand_includes};
use weavon::rag::{clean_ast_for_llm, resolve_relative_urls};
use weavon::{
    Context, DiagnosticFormat, Error, Extension, ReaderOptions, Result, WEAVON_VERSION,
    render_human, render_json, render_sarif,
};

use crate::native::NativeSettings;
use crate::settings::Settings;

/// Runs the steps before the filters, in this order: `x_include`,
/// `x_diagrams` and `x_crossref` when the reader has the extension, then
/// the citation resolver of `--resolve-citations`. Thus `--citeproc` sees
/// the numbered cross-references and the resolved references.
pub(super) fn expand(
    doc: &mut Pandoc,
    inputs: &[String],
    reader_options: &ReaderOptions,
    writer: &str,
    settings: &Settings,
    context: &mut Context,
) -> Result<()> {
    let extensions = reader_options.extensions;
    if extensions.contains(Extension::XInclude) {
        let include = IncludeOptions {
            source_file: inputs.first().filter(|input| *input != "-").cloned(),
            reader_options: reader_options.clone(),
            root: settings.native.include_root.clone(),
            allow_outside_root: settings.native.allow_include_outside,
            ..IncludeOptions::default()
        };
        expand_includes(doc, &include, context)?;
    }
    if extensions.contains(Extension::XDiagrams)
        && let Some(output) = DiagramOutput::for_writer(writer)
    {
        let diagrams = DiagramOptions {
            output,
            cache_dir: settings.native.diagram_cache.clone(),
            ..DiagramOptions::default()
        };
        expand_diagrams(doc, &diagrams, context)?;
    }
    if extensions.contains(Extension::XCrossref) {
        let crossref = CrossrefOptions {
            chapters: chapters_from_meta(&doc.meta),
            number_sections: settings.number_sections,
        };
        resolve_crossrefs(doc, &crossref, context)?;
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
/// diagnostics as text.
pub(super) fn print_diagnostics(native: &NativeSettings, context: &Context, error: Option<&Error>) {
    let diagnostics = context.diagnostics();
    let format = match native.diagnostics {
        Some(format) => format,
        None if error.is_some() && !diagnostics.is_empty() => DiagnosticFormat::Human,
        None => return,
    };
    if format == DiagnosticFormat::Human
        && let Some(error) = error
        && diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message == error.to_string())
    {
        *SHOWN_ERROR.lock().unwrap_or_else(PoisonError::into_inner) = Some(error.to_string());
    }
    let sources = context.source_map();
    let text = match format {
        DiagnosticFormat::Human => {
            render_human(diagnostics, sources, std::io::stderr().is_terminal())
        }
        DiagnosticFormat::Json => render_json(diagnostics, sources),
        DiagnosticFormat::Sarif => render_sarif(diagnostics, sources, WEAVON_VERSION),
    };
    let _ = std::io::stderr().write_all(text.as_bytes());
}
