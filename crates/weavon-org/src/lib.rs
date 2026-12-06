//! Reads and writes Emacs Org-mode documents.

#![forbid(unsafe_code)]

mod reader;
mod shared;
mod writer;

use std::sync::Arc;

use weavon_core::{Reader, TemplateWriter, Writer};

/// Returns the text reader for Org.
pub fn reader(format: &str) -> Option<Reader> {
    (format == "org").then(|| Reader::Text(Arc::new(reader::read)))
}

/// Returns the text writer for Org.
pub fn writer(format: &str) -> Option<Writer> {
    (format == "org").then(|| Writer::Text(Arc::new(TemplateWriter(writer::write))))
}

#[cold]
#[inline(never)]
pub(crate) fn app_err_fmt(args: std::fmt::Arguments<'_>) -> weavon_core::Error {
    weavon_core::Error::App(args.to_string().into())
}

#[cold]
#[inline(never)]
pub(crate) fn parse_err(msg: &str) -> weavon_core::Error {
    weavon_core::Error::Parse(msg.into())
}

#[cfg(test)]
mod oracle_cases;
#[cfg(test)]
mod tests;
