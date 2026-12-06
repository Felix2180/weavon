//! Reads and writes EPUB archives.

#![forbid(unsafe_code)]

mod path;
mod reader;
mod tree;
mod writer;
mod xhtml;

use std::sync::Arc;

use weavon_core::{Reader, Writer};
use weavon_html::EpubVersion;

/// Returns the EPUB reader for EPUB 2 and EPUB 3 archives.
pub fn reader(format: &str) -> Option<Reader> {
    (format == "epub").then(|| Reader::Binary(Arc::new(reader::EpubReader)))
}

/// Returns the writer for the requested EPUB version.
pub fn writer(format: &str) -> Option<Writer> {
    let version = match format {
        "epub2" => EpubVersion::Epub2,
        "epub" | "epub3" => EpubVersion::Epub3,
        _ => return None,
    };
    Some(Writer::Binary(Arc::new(writer::EpubWriter(version))))
}

#[cold]
#[inline(never)]
pub(crate) fn app_err(msg: &str) -> weavon_core::Error {
    weavon_core::Error::App(msg.into())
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
