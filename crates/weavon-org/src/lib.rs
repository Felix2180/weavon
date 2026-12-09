//! Reads and writes Emacs Org-mode documents.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![forbid(unsafe_code)]

mod reader;
mod shared;
mod writer;

use std::sync::Arc;

use weavon_core::{Reader, TemplateWriter, Writer};

/// Returns the text reader for Org.
pub fn reader(format: &str) -> Option<Reader> {
    (format == "org").then(|| {
        Reader::Text(Arc::new(
            |sources: &weavon_core::Sources,
             options: &weavon_core::ReaderOptions,
             context: &mut weavon_core::Context| {
                reader::read(sources, options, context).map_err(Into::into)
            },
        ))
    })
}

/// Returns the text writer for Org.
pub fn writer(format: &str) -> Option<Writer> {
    (format == "org").then(|| {
        Writer::Text(Arc::new(TemplateWriter::from_fn(
            |doc, options, context| writer::write(doc, options, context).map_err(Into::into),
        )))
    })
}

#[cold]
#[inline(never)]
pub(crate) fn app_err_fmt(args: std::fmt::Arguments<'_>) -> weavon_core::Error {
    weavon_core::Error::App(weavon_core::shared::text_owned(args.to_string()))
}

#[cold]
#[inline(never)]
pub(crate) fn parse_err(msg: &str) -> weavon_core::Error {
    weavon_core::Error::Parse(weavon_core::shared::text_from(msg))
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
mod oracle_cases;
#[cfg(test)]
mod tests;
