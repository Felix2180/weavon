//! Spreadsheet and presentation formats for Weavon.

#![forbid(unsafe_code)]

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
    weavon_core::Error::App(msg.into())
}

#[cold]
#[inline(never)]
pub(crate) fn app_err_fmt(args: std::fmt::Arguments<'_>) -> weavon_core::Error {
    weavon_core::Error::App(args.to_string().into())
}

#[cold]
#[inline(never)]
pub(crate) fn parse_err_fmt(args: std::fmt::Arguments<'_>) -> weavon_core::Error {
    weavon_core::Error::Parse(args.to_string().into())
}

#[cfg(test)]
mod tests;
