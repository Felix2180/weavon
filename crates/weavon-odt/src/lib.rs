//! <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> compatible ODT, FODT, and OpenDocument readers and writers.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::disallowed_methods))]

mod ns;
mod reader;

use std::sync::Arc;

use weavon_ast::Pandoc;
use weavon_core::{BinaryReader, Context, Reader, ReaderOptions, Result, Sources, TextReader};

/// Returns the ODT or FODT reader for `"odt"` and `"fodt"`.
pub fn reader(format: &str) -> Option<Reader> {
    match format {
        "odt" => Some(Reader::Binary(Arc::new(OdtReader))),
        "fodt" => Some(Reader::Text(Arc::new(FodtReader))),
        _ => None,
    }
}

struct OdtReader;

impl BinaryReader for OdtReader {
    fn read(&self, bytes: &[u8], options: &ReaderOptions, context: &mut Context) -> Result<Pandoc> {
        (reader::read_odt(bytes, options, context)).map_err(Into::into)
    }
}

struct FodtReader;

impl TextReader for FodtReader {
    fn read(
        &self,
        sources: &Sources,
        options: &ReaderOptions,
        context: &mut Context,
    ) -> Result<Pandoc> {
        (reader::read_fodt(sources, options, context)).map_err(Into::into)
    }
}

mod writer;

/// Returns an OpenDocument writer for a supported format.
pub fn writer(format: &str) -> Option<weavon_core::Writer> {
    writer::writer(format)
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
