//! Spreadsheet and presentation formats for Weavon.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod package;
mod pptx;
mod xlsx;

pub use xlsx::{SheetTable, SheetValue, extract_sheet_rows, extract_sheet_values};

use weavon_core::{Reader, Writer};

/// Returns a reader for the requested format, if available.
pub fn reader(format: &str) -> Option<Reader> {
    match format {
        "xlsx" => Some(Reader::Binary(std::sync::Arc::new(xlsx::XlsxReader))),
        "pptx" => Some(Reader::Binary(std::sync::Arc::new(pptx::PptxReader))),
        _ => None,
    }
}

/// Returns a writer for the requested format, if available.
pub fn writer(format: &str) -> Option<Writer> {
    match format {
        "pptx" => Some(Writer::Binary(std::sync::Arc::new(pptx::PptxWriter))),
        _ => None,
    }
}

#[cold]
#[inline(never)]
pub(crate) fn app_err(msg: &str) -> weavon_core::Error {
    weavon_core::Error::App(weavon_core::shared::text_from(msg))
}

#[cold]
#[inline(never)]
pub(crate) fn app_err_fmt(args: std::fmt::Arguments<'_>) -> weavon_core::Error {
    weavon_core::Error::App(weavon_core::shared::text_owned(args.to_string()))
}

#[cold]
#[inline(never)]
pub(crate) fn parse_err_fmt(args: std::fmt::Arguments<'_>) -> weavon_core::Error {
    weavon_core::Error::Parse(weavon_core::shared::text_owned(args.to_string()))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BoxError(pub(crate) Box<weavon_core::Error>);

impl std::fmt::Display for BoxError {
    #[cold]
    #[inline(never)]
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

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
mod tests;
