//! "Did you mean?" hints for unknown names in native mode (ADR 34 item 4).
//!
//! Compat mode never calls these functions, so its messages stay equal to
//! Pandoc 3.13.

use weavon::{CompatMode, Error, did_you_mean, formats, supported_extensions_for_mode};

use crate::info::{input_formats, output_formats};
use crate::opts::OPTIONS;

use super::NATIVE_OPTIONS;

/// Returns the hint line for an unknown option as the user typed it, for
/// example `Did you mean '--embed-resources'?` for `--embed-resourcez`.
pub fn option_hint(typed: &str) -> Option<String> {
    let name = typed.strip_prefix("--")?;
    let known = OPTIONS
        .iter()
        .flat_map(crate::opts::OptDef::long_names)
        .chain(NATIVE_OPTIONS.iter().map(|def| def.long))
        .chain(["compat"]);
    did_you_mean(name, known).map(|near| format!("Did you mean '--{near}'?"))
}

/// The hint for a missing PDF program, for example `pdflatex`.
pub const PDF_ENGINE_HINT: &str =
    "Use --pdf-engine=embedded to make the PDF with the built-in engine, which needs no TeX.";

/// Returns the hint line for an unknown format or extension, or for a
/// missing PDF program ([`PDF_ENGINE_HINT`]).
///
/// `args` are the arguments of the command line. An extension name ends at
/// a `+` or a `-`, so `markdown+fenced-divs` gives the unknown extension
/// `fenced`. The hint also tries the text up to the next `+` in the
/// argument, `fenced-divs`, which gives `fenced_divs`.
pub fn error_hint(error: &Error, args: &[String]) -> Option<String> {
    let mode = CompatMode::Native;
    let near = match error {
        Error::PdfProgramNotFound(_) => return Some(PDF_ENGINE_HINT.to_owned()),
        Error::UnknownReader(name) => did_you_mean(
            name,
            input_formats().chain(formats::native_reader_names().iter().copied()),
        )?
        .to_owned(),
        Error::UnknownWriter(name) => did_you_mean(
            name,
            output_formats().chain(formats::native_writer_names().iter().copied()),
        )?
        .to_owned(),
        Error::UnsupportedExtension { extension, format } => {
            let names: Vec<&str> = supported_extensions_for_mode(format, mode)
                .iter()
                .map(weavon::Extension::name)
                .collect();
            let typed = typed_extension(args, extension);
            typed
                .as_deref()
                .and_then(|typed| did_you_mean(typed, names.iter().copied()))
                .or_else(|| did_you_mean(extension, names.iter().copied()))?
                .to_owned()
        }
        _ => return None,
    };
    Some(format!("Did you mean '{near}'?"))
}

/// Returns the text in an argument from the extension name up to the next
/// `+`, when it is longer than the name.
fn typed_extension(args: &[String], extension: &str) -> Option<String> {
    args.iter().find_map(|arg| {
        let lower = arg.to_lowercase();
        ["+", "-"].iter().find_map(|sign| {
            let start = lower.find(&format!("{sign}{extension}"))? + 1;
            let tail = &lower[start..];
            let end = tail.find('+').unwrap_or(tail.len());
            (end > extension.len()).then(|| tail[..end].to_owned())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_formats_and_extensions_get_hints() {
        assert_eq!(
            option_hint("--tabel-of-contents").as_deref(),
            Some("Did you mean '--table-of-contents'?")
        );
        assert_eq!(
            option_hint("--keep-goin").as_deref(),
            Some("Did you mean '--keep-going'?")
        );
        assert_eq!(option_hint("-x"), None);
        let hint = |error: Error, args: &[&str]| {
            let args: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
            error_hint(&error, &args)
        };
        assert_eq!(
            hint(Error::UnknownWriter("docux".into()), &[]).as_deref(),
            Some("Did you mean 'docx'?")
        );
        assert_eq!(
            hint(Error::UnknownReader("obsidain".into()), &[]).as_deref(),
            Some("Did you mean 'obsidian'?")
        );
        let extension = Error::UnsupportedExtension {
            extension: "fenced".into(),
            format: "markdown".into(),
        };
        assert_eq!(
            hint(extension, &["-f", "markdown+fenced-divs"]).as_deref(),
            Some("Did you mean 'fenced_divs'?")
        );
        assert_eq!(hint(Error::App("x".into()), &[]), None);
        assert_eq!(
            hint(Error::PdfProgramNotFound("'pdflatex'".into()), &[]).as_deref(),
            Some(PDF_ENGINE_HINT)
        );
    }
}
