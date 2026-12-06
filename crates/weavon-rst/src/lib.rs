//! Reads and writes reStructuredText documents.

mod reader;
mod writer;

use std::sync::Arc;

use weavon_core::{Reader, TemplateWriter, Writer};

/// Returns the reader for `rst`.
pub fn reader(format: &str) -> Option<Reader> {
    (format == "rst").then(|| Reader::Text(Arc::new(reader::read)))
}

/// Returns the writer for `rst`.
pub fn writer(format: &str) -> Option<Writer> {
    (format == "rst").then(|| Writer::Text(Arc::new(TemplateWriter(writer::write))))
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
