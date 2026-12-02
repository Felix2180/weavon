//! The Lua sources of the crate. `build.rs` compresses each source with
//! zlib; a source is decompressed once, when a Lua state first needs it.

use std::io::Read as _;
use std::sync::OnceLock;

/// Decompresses `stream` into `cell` at the first call. The build makes
/// each stream from a UTF-8 file, so the result is empty only if the build
/// output is damaged.
fn inflate(cell: &'static OnceLock<String>, stream: &[u8]) -> &'static str {
    cell.get_or_init(|| {
        let mut text = String::new();
        match flate2::read::ZlibDecoder::new(stream).read_to_string(&mut text) {
            Ok(_) => text,
            Err(_) => String::new(),
        }
    })
}

macro_rules! chunk {
    ($(#[$doc:meta])* $name:ident, $file:literal) => {
        $(#[$doc])*
        pub(crate) fn $name() -> &'static str {
            static TEXT: OnceLock<String> = OnceLock::new();
            static STREAM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/", $file, ".zlib"));
            inflate(&TEXT, STREAM)
        }
    };
}

chunk!(
    /// The Lua part of the module `pandoc` (`src/prelude.lua`).
    prelude,
    "prelude.lua"
);
chunk!(
    /// The documentation tables of the module (`src/docs.lua`).
    docs,
    "docs.lua"
);
chunk!(
    /// The module `pandoc.cli` (`src/cli.lua`).
    cli,
    "cli.lua"
);
chunk!(
    /// The module `re` of LPeg 1.1.0 (`lpeg-1.1.0/re.lua`).
    re,
    "re.lua"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_chunk_decompresses_to_its_source() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let chunks = [
            ("src/prelude.lua", prelude()),
            ("src/docs.lua", docs()),
            ("src/cli.lua", cli()),
            ("lpeg-1.1.0/re.lua", re()),
        ];
        for (path, chunk) in chunks {
            let source = std::fs::read_to_string(root.join(path)).unwrap_or_default();
            assert!(!source.is_empty(), "{path}");
            assert_eq!(chunk, source, "{path}");
        }
    }
}
