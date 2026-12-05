//! Compression for embedded data in Weavon build scripts.

use std::io::{self, Write};
use std::num::NonZeroU64;

/// Compresses a zlib stream. Optimized builds use five Zopfli iterations.
pub fn zlib(raw: &[u8]) -> io::Result<Vec<u8>> {
    if std::env::var("OPT_LEVEL").is_ok_and(|level| level != "0") {
        let options = zopfli::Options {
            iteration_count: NonZeroU64::MIN.saturating_add(4),
            ..Default::default()
        };
        let mut out = Vec::new();
        zopfli::compress(options, zopfli::Format::Zlib, raw, &mut out)?;
        Ok(out)
    } else {
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        encoder.write_all(raw)?;
        encoder.finish()
    }
}
