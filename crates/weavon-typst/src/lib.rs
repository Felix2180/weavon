//! Reads and writes Typst documents.

#![forbid(unsafe_code)]

mod reader;
mod writer;

use std::sync::Arc;

use weavon_core::{Reader, TemplateWriter, Writer};

/// Returns the reader for Typst.
pub fn reader(format: &str) -> Option<Reader> {
    (format == "typst").then(|| Reader::Text(Arc::new(reader::read)))
}

/// Returns the writer for Typst.
pub fn writer(format: &str) -> Option<Writer> {
    (format == "typst").then(|| {
        Writer::Text(Arc::new(TemplateWriter(
            |doc: &weavon_ast::Pandoc,
             options: &weavon_core::WriterOptions,
             context: &mut weavon_core::Context| {
                writer::write(doc, options, context).map(weavon_ast::Text::from)
            },
        )))
    })
}

#[cold]
#[inline(never)]
pub(crate) fn parse_err_fmt(args: std::fmt::Arguments<'_>) -> weavon_core::Error {
    weavon_core::Error::Parse(args.to_string().into())
}

#[cfg(test)]
mod span_tests;
#[cfg(test)]
mod tests;
