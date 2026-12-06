//! Lazily inflated compressed lookup tables for `weavon-archive`.

use std::io::Read as _;
use std::sync::OnceLock;

static BLOB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/cold-tables.zlib"));
include!(concat!(env!("OUT_DIR"), "/cold-tables.rs"));

static CACHE: OnceLock<String> = OnceLock::new();

#[inline(never)]
pub(crate) fn get(id: usize) -> &'static str {
    let text = CACHE.get_or_init(|| {
        let mut out = String::with_capacity(UNCOMPRESSED_LEN);
        if flate2::read::ZlibDecoder::new(BLOB)
            .read_to_string(&mut out)
            .is_ok()
        {
            out
        } else {
            String::new()
        }
    });
    let (start, end) = SLOTS.get(id).copied().unwrap_or((0, 0));
    text.get(start as usize..end as usize).unwrap_or_default()
}
