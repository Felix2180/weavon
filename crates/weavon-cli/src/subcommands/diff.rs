//! `weavon diff`: a semantic diff of two documents (ADR 34 item 7).

use std::io::IsTerminal;

use weavon::ast::Pandoc;
use weavon::ast::diff::{DiffOptions, DiffStats, diff_documents, render_criticmarkup_diff};
use weavon::{
    CompatMode, Context, Error, Extension, Output, Result, WriterOptions, default_extensions,
    formats,
};

use super::args::{Arg, Args};
use super::document::{LoadOptions, load, native_context, note, write_output};

pub(super) const USAGE: &str = "\
Usage: weavon diff OLD NEW [OPTIONS]

Compares two documents block by block and word by word. The inputs can
have any input format.

Options:
  -f, --from FORMAT       The input format of both documents.
      --from-old FORMAT   The input format of OLD.
      --from-new FORMAT   The input format of NEW.
  -t, --to FORMAT         criticmarkup, html, markdown, docx, json or pdf.
                          The default comes from the extension of -o, else
                          criticmarkup. The built-in engine writes the PDF.
      --author NAME       The author of each change.
      --date ISO          The date of each change.
      --no-word-level     Compare whole blocks only.
      --stats             Write the counts of the changes to standard error.
  -s, --standalone        Write a complete HTML page.
  -o, --output FILE       Write to FILE instead of standard output.
  -h, --help              Show this text.
";

const KNOWN: &[&str] = &[
    "from",
    "from-old",
    "from-new",
    "to",
    "author",
    "date",
    "no-word-level",
    "stats",
    "standalone",
    "output",
    "help",
];

/// The output forms of a diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiffFormat {
    CriticMarkup,
    Html,
    Markdown,
    Docx,
    Json,
    Pdf,
}

impl DiffFormat {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "criticmarkup" => Self::CriticMarkup,
            "html" | "html5" => Self::Html,
            "markdown" | "md" => Self::Markdown,
            "docx" => Self::Docx,
            "json" => Self::Json,
            "pdf" => Self::Pdf,
            _ => return None,
        })
    }

    fn for_output(path: Option<&str>) -> Self {
        let extension = path
            .and_then(|path| path.rsplit_once('.'))
            .map(|(_, extension)| extension.to_ascii_lowercase());
        match extension.as_deref() {
            Some("docx") => Self::Docx,
            Some("html" | "htm") => Self::Html,
            Some("md" | "markdown") => Self::Markdown,
            Some("json") => Self::Json,
            Some("pdf") => Self::Pdf,
            _ => Self::CriticMarkup,
        }
    }
}

pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let mut args = Args::new("diff", KNOWN, arguments);
    let (mut from, mut from_old, mut from_new) = (None, None, None);
    let mut to = None;
    let mut options = DiffOptions::default();
    let (mut stats, mut standalone) = (false, false);
    let mut output = None;
    let mut inputs = Vec::new();
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Option(name, value) => match name.as_str() {
                "-f" | "--from" => from = Some(args.value(&name, value)?),
                "--from-old" => from_old = Some(args.value(&name, value)?),
                "--from-new" => from_new = Some(args.value(&name, value)?),
                "-t" | "--to" => {
                    let format = args.value(&name, value)?;
                    to = Some(DiffFormat::parse(&format).ok_or_else(|| {
                        Error::Option(format!(
                            "weavon diff: unknown output format '{format}'. The formats are criticmarkup, html, markdown, docx, json and pdf."
                        ).into())
                    })?);
                }
                "--author" => options.author = Some(args.value(&name, value)?.into()),
                "--date" => options.date = Some(args.value(&name, value)?.into()),
                "--no-word-level" => {
                    args.flag(&name, value)?;
                    options.word_level = false;
                }
                "--stats" => {
                    args.flag(&name, value)?;
                    stats = true;
                }
                "-s" | "--standalone" => {
                    args.flag(&name, value)?;
                    standalone = true;
                }
                "-o" | "--output" => output = Some(args.value(&name, value)?),
                _ => return Err(args.unknown(&name)),
            },
            Arg::Positional(path) if inputs.len() < 2 => inputs.push(path),
            Arg::Positional(path) => return Err(args.extra(&path)),
        }
    }
    let [old_path, new_path] = inputs.as_slice() else {
        return Err(Error::Option(
            "weavon diff: give two inputs, OLD and NEW.\nTry weavon diff --help for more information."
                .into(),
        ));
    };
    let read = |path: &str, format: Option<String>| -> Result<Pandoc> {
        let options = LoadOptions {
            from: format,
            ..LoadOptions::default()
        };
        Ok(load(Some(path), &options, &mut native_context())?.doc)
    };
    // A binary output to a terminal fails before any read or render.
    let format = to.unwrap_or_else(|| DiffFormat::for_output(output.as_deref()));
    let binary = match format {
        DiffFormat::Docx => Some("docx"),
        DiffFormat::Pdf => Some("pdf"),
        _ => None,
    };
    if let Some(name) = binary
        && output.is_none()
        && std::io::stdout().is_terminal()
    {
        return Err(Error::App(format!(
            "Cannot write {name} output to terminal.\nSpecify an output file using the -o option."
        ).into()));
    }
    let old = read(old_path, from_old.or_else(|| from.clone()))?;
    let new = read(new_path, from_new.or(from))?;
    let result = diff_documents(&old, &new, &options);
    if stats {
        note(&stats_line(&result.stats));
    }
    let bytes = render(&result.document, format, standalone)?;
    write_output(output.as_deref(), &bytes)?;
    Ok(0)
}

fn stats_line(stats: &DiffStats) -> String {
    format!(
        "Blocks: {} unchanged, {} added, {} removed, {} modified. Words: {} added, {} removed.",
        stats.blocks_unchanged,
        stats.blocks_added,
        stats.blocks_removed,
        stats.blocks_modified,
        stats.words_added,
        stats.words_removed
    )
}

fn render(doc: &Pandoc, format: DiffFormat, standalone: bool) -> Result<Vec<u8>> {
    let (writer, extra) = match format {
        DiffFormat::CriticMarkup => {
            let mut text = render_criticmarkup_diff(doc);
            if !text.ends_with('\n') {
                text.push('\n');
            }
            return Ok(text.into_bytes());
        }
        DiffFormat::Html => ("html", None),
        DiffFormat::Markdown => ("markdown", Some(Extension::XCriticmarkup)),
        DiffFormat::Docx => ("docx", None),
        DiffFormat::Json => ("json", None),
        // The embedded engine draws the `insertion` and `deletion` marks
        // as colored, underlined and struck-through text.
        DiffFormat::Pdf => {
            let mut options = WriterOptions::default();
            options.native_features = true;
            return weavon_pdf::write_embedded_pdf_from_writer_options(
                doc,
                &options,
                &mut native_context(),
            );
        }
    };
    let mut context = native_context();
    let mut options = WriterOptions::default();
    options.extensions = default_extensions(writer);
    options.native_features = true;
    if let Some(extension) = extra {
        options.extensions.enable(extension);
    }
    let output = write(doc, writer, &options, &mut context)?;
    Ok(match output {
        Output::Binary(bytes) => bytes,
        Output::Text(mut text) => {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            if format == DiffFormat::Html && standalone {
                html_page(&text).into_bytes()
            } else {
                text.into_string().into_bytes()
            }
        }
    })
}

fn write(
    doc: &Pandoc,
    name: &str,
    options: &WriterOptions,
    context: &mut Context,
) -> Result<Output> {
    formats::writer_with_mode(name, CompatMode::Native)
        .ok_or_else(|| Error::UnknownWriter(name.into()))?
        .write(doc, options, context)
}

/// Returns a complete HTML page around a diff fragment.
fn html_page(body: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>Diff</title>\n<style>\n\
         ins {{ background: #e6ffec; text-decoration: none; }}\n\
         del {{ background: #ffebe9; }}\n\
         </style>\n</head>\n<body>\n{body}</body>\n</html>\n"
    )
}
