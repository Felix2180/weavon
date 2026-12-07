//! Hot JSON encoding, one-pass decoding, canonical validation, and Haskell formatting.

use std::io;

#[doc(hidden)]
pub mod decimal;
#[doc(hidden)]
pub mod encode;
#[doc(hidden)]
pub mod fast;
#[doc(hidden)]
pub mod haskell;
#[doc(hidden)]
pub mod swar;
#[doc(hidden)]
pub mod unescape;
#[doc(hidden)]
pub mod validate;

pub use haskell::{show_char, show_double, show_string};
pub use validate::is_canonical_pandoc_json;

use crate::Pandoc;

/// A type that the JSON writer can write: each type of the document model,
/// and a `Vec` or a slice of them.
pub trait ToJson: encode::Encode {}

impl<T: encode::Encode + ?Sized> ToJson for T {}

/// Writes a document as JSON, with the same bytes as `pandoc -t json` and no final newline.
pub fn to_json(doc: &Pandoc) -> String {
    // A top-level block averages ~400-550 bytes of JSON, so pre-sizing at
    // 512 bytes per block avoids multi-megabyte buffer reallocations.
    let mut out = Vec::with_capacity(doc.blocks.len().saturating_mul(512).max(64));
    encode::Encode::encode(doc, &mut out);
    String::from_utf8(out).unwrap_or_default()
}

/// Writes a part of a document as JSON, for example one block for a filter.
pub fn value_to_json<T: ToJson + ?Sized>(value: &T) -> String {
    let mut out = Vec::new();
    value.encode(&mut out);
    String::from_utf8(out).unwrap_or_default()
}

/// Writes a document as JSON to `writer`.
pub fn write_json<W: io::Write>(doc: &Pandoc, mut writer: W) -> io::Result<()> {
    to_json_writer(doc, &mut writer)
}

/// Writes a document as JSON to `writer`, with the bytes of [`to_json`].
///
/// The encoder writes pieces of about 64 KiB, so the JSON text of a large
/// document is never in memory as a whole. Give a buffered writer only when
/// `writer` is slow for small writes; the pieces are already large.
pub fn to_json_writer<W: io::Write + ?Sized>(doc: &Pandoc, writer: &mut W) -> io::Result<()> {
    encode::encode_pandoc_to(doc, writer)
}
