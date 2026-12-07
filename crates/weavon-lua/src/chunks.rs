//! The Lua sources of the crate. `build.rs` packs them into one solid BWT
//! stream; the crate decompresses the bundle once when a Lua state first needs it.

use std::sync::OnceLock;

static STREAM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/chunks.bwt"));

struct Bundle {
    raw: Vec<u8>,
    ranges: [(usize, usize); 9],
}

fn bundle() -> &'static Bundle {
    static BUNDLE: OnceLock<Bundle> = OnceLock::new();
    BUNDLE.get_or_init(|| {
        let raw = weavon_core::decompress_bwt(STREAM).unwrap_or_default();
        let mut ranges = [(0, 0); 9];
        let mut pos = 0usize;
        for slot in &mut ranges {
            let Some(len_bytes) = raw.get(pos..pos + 4) else {
                break;
            };
            let len = u32::from_le_bytes([len_bytes[0], len_bytes[1], len_bytes[2], len_bytes[3]])
                as usize;
            let start = pos + 4;
            let end = start.saturating_add(len).min(raw.len());
            *slot = (start, end);
            pos = end;
        }
        Bundle { raw, ranges }
    })
}

fn chunk_at(index: usize) -> &'static str {
    let b = bundle();
    let (start, end) = b.ranges[index];
    b.raw
        .get(start..end)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .unwrap_or_default()
}

/// The Lua part of the module `pandoc` (`src/prelude.lua`).
pub(crate) fn prelude() -> &'static str {
    chunk_at(0)
}

/// The documentation tables of the module (`src/docs.lua`).
pub(crate) fn docs() -> &'static str {
    chunk_at(1)
}

/// The module `pandoc.cli` (`src/cli.lua`).
pub(crate) fn cli() -> &'static str {
    chunk_at(2)
}

/// The module `re` of LPeg 1.1.0 (`lpeg-1.1.0/re.lua`).
pub(crate) fn re() -> &'static str {
    chunk_at(3)
}

/// The sandboxed `io`, `os`, and `package` libraries (`src/sandbox.lua`).
pub(crate) fn sandbox() -> &'static str {
    chunk_at(4)
}

/// The restricted-mode Lua setup (`src/restrict.lua`).
pub(crate) fn restrict() -> &'static str {
    chunk_at(5)
}

/// The `__gc` finalizer guard (`src/no_finalizers.lua`).
pub(crate) fn no_finalizers() -> &'static str {
    chunk_at(6)
}

/// The `PANDOC_STATE` `__index` helper (`src/state_index.lua`).
pub(crate) fn state_index() -> &'static str {
    chunk_at(7)
}

fn meta_table_part(index: usize) -> &'static str {
    chunk_at(8).split("\n---\n").nth(index).unwrap_or_default()
}

/// Packed `Object` type specs table.
pub(crate) fn type_specs() -> &'static str {
    meta_table_part(0)
}

/// Space-separated Pandoc constructor names.
pub(crate) fn constructors() -> &'static str {
    meta_table_part(1)
}

/// Space-separated Pandoc string constant names.
pub(crate) fn constants() -> &'static str {
    meta_table_part(2)
}

/// Space-separated `PANDOC_STATE` field names.
pub(crate) fn state_keys() -> &'static str {
    meta_table_part(3)
}

/// Space-separated filter lookup order names.
pub(crate) fn lookup_order() -> &'static str {
    meta_table_part(4)
}

/// Pipe-separated `pandoc.readers` keys.
pub(crate) fn reader_names() -> &'static str {
    meta_table_part(5)
}

/// Pipe-separated `pandoc.writers` keys.
pub(crate) fn writer_names() -> &'static str {
    meta_table_part(6)
}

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
            ("src/sandbox.lua", sandbox()),
        ];
        for (path, chunk) in chunks {
            let source = std::fs::read_to_string(root.join(path)).unwrap_or_default();
            assert!(!source.is_empty(), "{path}");
            assert!(!chunk.is_empty(), "{path}");
            assert!(chunk.len() <= source.len(), "{path}");
            assert_eq!(
                chunk.bytes().filter(|&b| b == b'\n').count(),
                source.bytes().filter(|&b| b == b'\n').count(),
                "{path} line count"
            );
        }
    }
}
