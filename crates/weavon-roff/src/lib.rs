//! Reads man and mdoc documents and writes man and ms documents.

#![forbid(unsafe_code)]

mod escape;
mod man;
mod mdoc;
mod writer;

use std::sync::Arc;

use weavon_core::{Reader, TemplateWriter, Writer};
use writer::Format;

/// Returns the reader for a supported format.
pub fn reader(format: &str) -> Option<Reader> {
    match format {
        "man" => Some(Reader::Text(Arc::new(man::read))),
        "mdoc" => Some(Reader::Text(Arc::new(mdoc::read))),
        _ => None,
    }
}

/// Returns the writer for a supported format.
pub fn writer(format: &str) -> Option<Writer> {
    let format = match format {
        "man" => Format::Man,
        "ms" => Format::Ms,
        _ => return None,
    };
    Some(Writer::Text(Arc::new(TemplateWriter(
        move |doc: &weavon_ast::Pandoc,
              options: &weavon_core::WriterOptions,
              context: &mut weavon_core::Context| {
            writer::write(format, doc, options, context).map(weavon_ast::Text::from)
        },
    ))))
}

#[cold]
#[inline(never)]
pub(crate) fn app_err(msg: &str) -> weavon_core::Error {
    weavon_core::Error::App(msg.into())
}

#[cold]
#[inline(never)]
pub(crate) fn parse_err(msg: &str) -> weavon_core::Error {
    weavon_core::Error::Parse(msg.into())
}

#[cold]
#[inline(never)]
pub(crate) fn parse_err_fmt(args: std::fmt::Arguments<'_>) -> weavon_core::Error {
    weavon_core::Error::Parse(args.to_string().into())
}

#[cfg(test)]
mod tests;
