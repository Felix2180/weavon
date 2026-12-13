//! AsciiDoc readers and writers.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![forbid(unsafe_code)]

mod reader;
mod writer;

use std::sync::Arc;

use weavon_core::{Error, FormatId, Reader, TemplateWriter, Writer};

/// Returns the reader for a supported format.
pub fn reader(format: &str) -> Option<Reader> {
    (format == FormatId::Asciidoc).then(|| {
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
    let dialect = match FormatId::from_name(format) {
        Some(FormatId::Asciidoc) => writer::Dialect::Modern,
        Some(FormatId::Asciidoctor) => writer::Dialect::Asciidoctor,
        Some(FormatId::AsciidocLegacy) => writer::Dialect::Legacy,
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

pub(crate) use weavon_core::error::BoxError;

pub(crate) type CrateResult<T> = std::result::Result<T, BoxError>;

#[cfg(test)]
mod tests;
