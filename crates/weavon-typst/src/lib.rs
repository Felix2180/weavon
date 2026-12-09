//! Reads and writes Typst documents.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![forbid(unsafe_code)]

mod reader;
mod writer;

use std::sync::Arc;

use weavon_core::{Reader, TemplateWriter, Writer};

/// Returns the reader for Typst.
pub fn reader(format: &str) -> Option<Reader> {
    (format == "typst").then(|| {
        Reader::Text(Arc::new(
            |sources: &weavon_core::Sources,
             options: &weavon_core::ReaderOptions,
             context: &mut weavon_core::Context| {
                reader::read(sources, options, context).map_err(Into::into)
            },
        ))
    })
}

/// Returns the writer for Typst.
pub fn writer(format: &str) -> Option<Writer> {
    (format == "typst").then(|| {
        Writer::Text(Arc::new(TemplateWriter::from_fn(
            |doc: &weavon_ast::Pandoc,
             options: &weavon_core::WriterOptions,
             context: &mut weavon_core::Context| {
                writer::write(doc, options, context)
                    .map(weavon_core::shared::text_owned)
                    .map_err(Into::into)
            },
        )))
    })
}

#[cold]
#[inline(never)]
pub(crate) fn parse_err_fmt(args: std::fmt::Arguments<'_>) -> weavon_core::Error {
    weavon_core::Error::Parse(weavon_core::shared::text_owned(args.to_string()))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BoxError(pub(crate) Box<weavon_core::Error>);

pub(crate) type CrateResult<T> = std::result::Result<T, BoxError>;

impl std::ops::Deref for BoxError {
    type Target = weavon_core::Error;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<weavon_core::Error> for BoxError {
    #[cold]
    #[inline(never)]
    fn from(err: weavon_core::Error) -> Self {
        Self(Box::new(err))
    }
}

impl From<BoxError> for weavon_core::Error {
    #[cold]
    #[inline(never)]
    fn from(err: BoxError) -> Self {
        *err.0
    }
}

#[cfg(test)]
mod span_tests;
#[cfg(test)]
mod tests;
