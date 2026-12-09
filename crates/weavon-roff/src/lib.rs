//! Reads man and mdoc documents and writes man and ms documents.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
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
        "man" => Some(Reader::Text(Arc::new(
            |s: &weavon_core::Sources,
             o: &weavon_core::ReaderOptions,
             c: &mut weavon_core::Context| { man::read(s, o, c).map_err(Into::into) },
        ))),
        "mdoc" => Some(Reader::Text(Arc::new(
            |s: &weavon_core::Sources,
             o: &weavon_core::ReaderOptions,
             c: &mut weavon_core::Context| { mdoc::read(s, o, c).map_err(Into::into) },
        ))),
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
            writer::write(format, doc, options, context)
                .map(weavon_core::shared::text_owned)
                .map_err(Into::into)
        },
    ))))
}

#[cold]
#[inline(never)]
pub(crate) fn app_err(msg: &str) -> weavon_core::Error {
    weavon_core::Error::App(weavon_core::shared::text_from(msg))
}

#[cold]
#[inline(never)]
pub(crate) fn parse_err(msg: &str) -> weavon_core::Error {
    weavon_core::Error::Parse(weavon_core::shared::text_from(msg))
}

#[cold]
#[inline(never)]
pub(crate) fn parse_err_fmt(args: std::fmt::Arguments<'_>) -> weavon_core::Error {
    weavon_core::Error::Parse(args.to_string().into())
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
