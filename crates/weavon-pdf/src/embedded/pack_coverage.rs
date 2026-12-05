//! Exact Unicode scalar coverage of the pinned optional font packs.
//!
//! Each table encodes sorted, inclusive `(start, end)` ranges from the pinned
//! font `cmap` tables in `weavon_data::fonts::FONT_PACKS` as unsigned LEB128
//! `(start - prev_end, end - start)` deltas. `W_PDF_GLYPH_MISSING` checks this
//! table before suggesting `weavon setup --fonts <pack>`, so a pack is never
//! recommended for a code point it cannot supply.

use std::sync::OnceLock;

include!(concat!(env!("OUT_DIR"), "/pack_coverage.rs"));

const RANGES_ZLIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pack_coverage.zlib"));

/// Returns `true` when the pinned font pack `pack` (`"cjk"`, `"arabic"`, or
/// `"math"`) maps `c` to a non-zero glyph.
pub(super) fn covers(pack: &str, c: char) -> bool {
    let range = match pack {
        "cjk" => CJK,
        "arabic" => ARABIC,
        "math" => MATH,
        _ => return false,
    };
    static RAW: OnceLock<Vec<u8>> = OnceLock::new();
    let raw = RAW.get_or_init(|| weavon_data::inflate_zlib(RANGES_ZLIB).unwrap_or_default());
    raw.get(range)
        .is_some_and(|table| contains(table, c as u32))
}

fn contains(table: &[u8], target: u32) -> bool {
    let mut i = 0usize;
    let mut prev = 0u32;
    while i < table.len() {
        let Some(gap) = read_varint(table, &mut i) else {
            return false;
        };
        let Some(span) = read_varint(table, &mut i) else {
            return false;
        };
        let start = prev.saturating_add(gap);
        let end = start.saturating_add(span);
        if target < start {
            return false;
        }
        if target <= end {
            return true;
        }
        prev = end;
    }
    false
}

fn read_varint(table: &[u8], index: &mut usize) -> Option<u32> {
    let mut value = 0u32;
    let mut shift = 0u32;
    while *index < table.len() && shift < 32 {
        let byte = table[*index];
        *index += 1;
        value |= u32::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
    }
    None
}
