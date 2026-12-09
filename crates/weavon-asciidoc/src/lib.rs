//! AsciiDoc readers and writers.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![forbid(unsafe_code)]

mod reader;
mod writer;

use std::sync::Arc;

use weavon_core::{Error, Reader, TemplateWriter, Writer};

/// Returns the reader for a supported format.
pub fn reader(format: &str) -> Option<Reader> {
    (format == "asciidoc").then(|| {
        Reader::Text(Arc::new(
            |s: &weavon_core::Sources,
             o: &weavon_core::ReaderOptions,
             c: &mut weavon_core::Context| {
                reader::read(s, o, c).map_err(Into::into)
            },
        ))
    })
}

/// Returns the writer for a supported format.
pub fn writer(format: &str) -> Option<Writer> {
    let dialect = match format {
        "asciidoc" => writer::Dialect::Modern,
        "asciidoctor" => writer::Dialect::Asciidoctor,
        "asciidoc_legacy" => writer::Dialect::Legacy,
        _ => return None,
    };
    Some(Writer::Text(Arc::new(TemplateWriter(
        move |document: &_, options: &_, context: &mut _| {
            writer::write(document, options, context, dialect).map_err(Into::into)
        },
    ))))
}

fn limit(kind: &str) -> Error {
    Error::Parse(weavon_core::shared::text_owned(weavon_data::concat3(
        "AsciiDoc ",
        kind,
        " limit exceeded",
    )))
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

impl std::fmt::Display for BoxError {
    #[cold]
    #[inline(never)]
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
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
mod tests;
