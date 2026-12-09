//! Reader and writer for Djot.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![forbid(unsafe_code)]

mod attrs;
mod inlines;
mod reader;
mod writer;

use std::sync::Arc;

use weavon_core::{Reader, TemplateWriter, Writer};

/// Returns the Djot reader for `djot`.
pub fn reader(format: &str) -> Option<Reader> {
    (format == "djot").then(|| {
        Reader::Text(Arc::new(
            |s: &weavon_core::Sources,
             o: &weavon_core::ReaderOptions,
             c: &mut weavon_core::Context| {
                reader::read(s, o, c).map_err(Into::into)
            },
        ))
    })
}

/// Returns the Djot writer for `djot`.
pub fn writer(format: &str) -> Option<Writer> {
    (format == "djot").then(|| {
        Writer::Text(Arc::new(TemplateWriter::from_fn(
            |doc: &weavon_ast::Pandoc,
             options: &weavon_core::WriterOptions,
             context: &mut weavon_core::Context| {
                writer::write(doc, options, context).map(weavon_core::shared::text_owned)
            },
        )))
    })
}

fn identifier(text: &str) -> String {
    let mut id = String::new();
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = !id.is_empty();
        } else if c.is_alphanumeric() || matches!(c, '-' | '_') {
            if space {
                id.push('-');
                space = false;
            }
            id.push(c);
        }
    }
    if id.is_empty() { "sec".into() } else { id }
}

fn depth_error() -> weavon_core::Error {
    weavon_core::Error::App(weavon_core::shared::text_from(
        "Djot exceeds the nesting limit",
    ))
}

fn size_error() -> weavon_core::Error {
    weavon_core::Error::App(weavon_core::shared::text_from(
        "Djot exceeds the conversion size limit",
    ))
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
