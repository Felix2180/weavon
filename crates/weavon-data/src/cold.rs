//! Lazily inflated Zopfli-compressed cold static texts and lookup tables
//! shared across Weavon crates.

#![allow(missing_docs)]

use std::sync::OnceLock;

static BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/cold-tables.zlib"));
include!(concat!(env!("OUT_DIR"), "/cold-tables.rs"));

static CACHE: OnceLock<String> = OnceLock::new();

#[inline(never)]
pub fn get(id: usize) -> &'static str {
    let text = CACHE.get_or_init(|| {
        let mut out = String::with_capacity(UNCOMPRESSED_LEN);
        if std::io::Read::read_to_string(&mut flate2::read::ZlibDecoder::new(BLOB), &mut out)
            .is_ok()
        {
            out
        } else {
            String::new()
        }
    });
    let Some(&[start, end]) = SLOTS.get(id..id + 2) else {
        return "";
    };
    text.get(start as usize..end as usize).unwrap_or_default()
}
