//! Rich Text Format (RTF) reader and writer.

#![forbid(unsafe_code)]

use std::sync::Arc;

use weavon_core::{Reader, TemplateWriter, Writer};

mod blocks;
mod lexer;
mod reader;
mod writer;
mod writer_math;

/// Returns the reader for the RTF format.
pub fn reader(format: &str) -> Option<Reader> {
    (format == "rtf").then(|| Reader::Text(Arc::new(reader::read)))
}

/// Returns the writer for the RTF format.
pub fn writer(format: &str) -> Option<Writer> {
    (format == "rtf").then(|| {
        Writer::Text(Arc::new(TemplateWriter(
            |doc: &weavon_ast::Pandoc,
             options: &weavon_core::WriterOptions,
             context: &mut weavon_core::Context| {
                writer::write(doc, options, context).map(weavon_ast::Text::from)
            },
        )))
    })
}
