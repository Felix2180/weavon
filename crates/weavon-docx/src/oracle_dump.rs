//! Saves each compat-mode DOCX input of the crate tests, so that a probe can
//! run Pandoc and `weavon` on the same input. Set `WEAVON_DOCX_ORACLE_DUMP`
//! to a folder to save the inputs.
//!
//! Each call saves one case folder `<test>/<NN>/` with the input, an `args`
//! file (one command-line argument for each line, run in the case folder),
//! and an `env` file. A case that uses a Weavon-only extension gets a `skip`
//! file with the reason.

#![allow(clippy::unwrap_used)]

use std::cell::Cell;
use std::path::{Path, PathBuf};

use weavon_ast::Pandoc;
use weavon_core::{
    CompatMode, Context, Extension, Extensions, ReaderOptions, Result, TrackChanges, WriterOptions,
};

/// The extensions that `pandoc --list-extensions=docx` names.
const DOCX_EXTENSIONS: [Extension; 8] = [
    Extension::AsciiIdentifiers,
    Extension::AutoIdentifiers,
    Extension::Citations,
    Extension::EastAsianLineBreaks,
    Extension::EmptyParagraphs,
    Extension::GfmAutoIdentifiers,
    Extension::NativeNumbering,
    Extension::Styles,
];

thread_local! {
    static NEXT: Cell<usize> = const { Cell::new(0) };
}

/// Reads `bytes` as `crate::convert::read_docx` does, and first saves the
/// input when the dump is on.
pub(crate) fn read_docx(
    bytes: &[u8],
    options: &ReaderOptions,
    context: &mut Context,
) -> Result<Pandoc> {
    if let Some(dir) = case_dir(context.compat_mode()) {
        std::fs::write(dir.join("input.docx"), bytes).unwrap();
        let track = match options.track_changes {
            TrackChanges::AcceptChanges => "accept",
            TrackChanges::RejectChanges => "reject",
            TrackChanges::AllChanges => "all",
        };
        let args = [
            "-f".to_owned(),
            docx_format(options.extensions),
            format!("--track-changes={track}"),
            "input.docx".to_owned(),
        ];
        finish(&dir, options.extensions, &args, None);
    }
    crate::convert::read_docx(bytes, options, context)
}

/// Saves the input of a DOCX writer test: the document as Pandoc JSON, the
/// resource `files`, and the options that have a command-line form.
pub(crate) fn writer_input(
    doc: &Pandoc,
    options: &WriterOptions,
    context: &mut Context,
    files: &[(&str, &[u8])],
) {
    let Some(dir) = case_dir(context.compat_mode()) else {
        return;
    };
    std::fs::write(dir.join("input.json"), weavon_ast::json::to_json(doc)).unwrap();
    for (name, bytes) in files {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
    let mut args = vec![
        "-f".to_owned(),
        "json".to_owned(),
        "-t".to_owned(),
        docx_format(options.extensions),
        format!("--dpi={}", options.dpi),
    ];
    if let Some(reference) = &options.reference_doc {
        args.push(format!("--reference-doc={reference}"));
    }
    args.extend([
        "-o".to_owned(),
        "out.docx".to_owned(),
        "input.json".to_owned(),
    ]);
    // Compat mode reads the host variable in the writer, not in
    // `Context::source_date_epoch`.
    let epoch = context
        .source_date_epoch()
        .map(|seconds| seconds.to_string())
        .or_else(|| {
            let value = context.host().environment_variable("SOURCE_DATE_EPOCH")?;
            Some(value.as_str().to_owned())
        });
    finish(&dir, options.extensions, &args, epoch);
}

/// Returns a new case folder for the running test, or `None` when the dump
/// is off or the mode is native.
fn case_dir(mode: CompatMode) -> Option<PathBuf> {
    let root = std::env::var_os("WEAVON_DOCX_ORACLE_DUMP")?;
    if mode.is_native() {
        return None;
    }
    let thread = std::thread::current();
    let test = thread.name()?.replace("::", ".");
    let index = NEXT.with(|next| next.replace(next.get() + 1));
    let dir = Path::new(&root).join(test).join(format!("{index:02}"));
    std::fs::create_dir_all(&dir).unwrap();
    Some(dir)
}

/// Returns `docx` with each DOCX extension turned on or off as in
/// `extensions`, for example `docx-ascii_identifiers+auto_identifiers…`.
fn docx_format(extensions: Extensions) -> String {
    let mut out = "docx".to_owned();
    for extension in DOCX_EXTENSIONS {
        out.push(if extensions.contains(extension) {
            '+'
        } else {
            '-'
        });
        out.push_str(extension.name());
    }
    out
}

fn finish(dir: &Path, extensions: Extensions, args: &[String], epoch: Option<String>) {
    std::fs::write(dir.join("args"), args.join("\n") + "\n").unwrap();
    let env = epoch.map_or_else(String::new, |value| format!("SOURCE_DATE_EPOCH={value}\n"));
    std::fs::write(dir.join("env"), env).unwrap();
    let other: Vec<_> = extensions
        .iter()
        .filter(|extension| !DOCX_EXTENSIONS.contains(extension))
        .map(Extension::name)
        .collect();
    if !other.is_empty() {
        let reason = format!("the extensions {} have no Pandoc form\n", other.join(", "));
        std::fs::write(dir.join("skip"), reason).unwrap();
    }
}
