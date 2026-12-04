//! Compresses the cold tables of `weavon_core::shared` with zlib.
//!
//! The NFC tables and the emoji tables are large, and a conversion uses them
//! only for some inputs. The crate keeps them compressed and inflates each
//! blob on its first use: `src/shared/nfc.rs` and `src/shared/emoji.rs` read the blobs.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

use flate2::Compression;
use flate2::write::ZlibEncoder;

/// The packed spans of the generated tables.
mod packed {
    /// The start and end byte offsets of a string in the text of its table.
    pub(crate) type Span = (u16, u16);

    /// Returns the string of `span` in `text`.
    pub(crate) fn text(text: &str, (start, end): Span) -> Option<&str> {
        text.get(usize::from(start)..usize::from(end))
    }
}

#[rustfmt::skip]
#[path = "data/nfc_tables.rs"]
mod nfc_tables;

#[rustfmt::skip]
#[path = "data/emoji_tables.rs"]
mod emoji_tables;

#[rustfmt::skip]
#[path = "data/entity_tables.rs"]
mod entity_tables;

fn varint(out: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn count(out: &mut Vec<u8>, len: usize) -> io::Result<()> {
    let len = u32::try_from(len).map_err(io::Error::other)?;
    out.extend(len.to_le_bytes());
    Ok(())
}

fn invalid(what: &str) -> io::Error {
    io::Error::other(format!("cannot pack {what}"))
}

/// Packs the NFC tables: three sections, each a little-endian `u32` row count
/// and then varint rows with deltas from the row before.
fn pack_nfc() -> io::Result<Vec<u8>> {
    use nfc_tables::{COMBINING_CLASSES, COMPOSITIONS, DECOMPOSITIONS, DECOMPOSITIONS_TEXT};
    let mut out = Vec::new();
    count(&mut out, COMBINING_CLASSES.len())?;
    let mut prev = 0;
    for &(low, high, class) in &COMBINING_CLASSES {
        let gap = low
            .checked_sub(prev)
            .ok_or_else(|| invalid("COMBINING_CLASSES"))?;
        varint(&mut out, gap);
        varint(&mut out, high - low);
        out.push(class);
        prev = high;
    }
    count(&mut out, DECOMPOSITIONS.len())?;
    let mut prev = 0;
    for &(c, span) in &DECOMPOSITIONS {
        let code = u32::from(c);
        let gap = code
            .checked_sub(prev)
            .ok_or_else(|| invalid("DECOMPOSITIONS"))?;
        varint(&mut out, gap);
        prev = code;
        let parts =
            packed::text(DECOMPOSITIONS_TEXT, span).ok_or_else(|| invalid("DECOMPOSITIONS"))?;
        out.push(u8::try_from(parts.chars().count()).map_err(io::Error::other)?);
        for part in parts.chars() {
            varint(&mut out, u32::from(part));
        }
    }
    count(&mut out, COMPOSITIONS.len())?;
    let mut prev = 0;
    for &(first, second, composite) in &COMPOSITIONS {
        let code = u32::from(first);
        let gap = code
            .checked_sub(prev)
            .ok_or_else(|| invalid("COMPOSITIONS"))?;
        varint(&mut out, gap);
        prev = code;
        varint(&mut out, u32::from(second));
        varint(&mut out, u32::from(composite));
    }
    Ok(out)
}

/// Packs the emoji tables as UTF-8 text: one line `{flag}{alias}\t{emoji}\n`
/// for each row of `EMOJI_BY_ALIAS`, in order. The flag is `+` when the row
/// is in `ALIAS_BY_EMOJI` and `-` when it is not. The loader sorts the `+`
/// rows by emoji to make `ALIAS_BY_EMOJI`, and takes their first characters
/// to make `EMOJI_STARTS`; this function checks that both come out equal.
fn pack_emoji() -> io::Result<Vec<u8>> {
    use emoji_tables::{ALIAS_BY_EMOJI, EMOJI_BY_ALIAS, EMOJI_STARTS, EMOJI_TEXT};
    let mut rows = Vec::with_capacity(EMOJI_BY_ALIAS.len());
    for &(alias, emoji) in &EMOJI_BY_ALIAS {
        let alias = packed::text(EMOJI_TEXT, alias).ok_or_else(|| invalid("EMOJI_BY_ALIAS"))?;
        let emoji = packed::text(EMOJI_TEXT, emoji).ok_or_else(|| invalid("EMOJI_BY_ALIAS"))?;
        if alias.is_empty() || alias.contains(['\t', '\n']) || emoji.contains(['\t', '\n']) {
            return Err(invalid("EMOJI_BY_ALIAS"));
        }
        rows.push((alias, emoji));
    }
    let mut first = vec![false; rows.len()];
    for &index in &ALIAS_BY_EMOJI {
        let slot = first
            .get_mut(usize::from(index))
            .ok_or_else(|| invalid("ALIAS_BY_EMOJI"))?;
        *slot = true;
    }
    let mut order: Vec<u16> = (0..rows.len())
        .filter(|&index| first.get(index) == Some(&true))
        .map(|index| u16::try_from(index).map_err(io::Error::other))
        .collect::<io::Result<_>>()?;
    order.sort_by_key(|&index| rows.get(usize::from(index)).map(|row| row.1));
    if order != ALIAS_BY_EMOJI {
        return Err(invalid("ALIAS_BY_EMOJI: the order of the loader differs"));
    }
    let mut starts: Vec<char> = order
        .iter()
        .filter_map(|&index| rows.get(usize::from(index))?.1.chars().next())
        .collect();
    starts.dedup();
    if starts != EMOJI_STARTS {
        return Err(invalid("EMOJI_STARTS: the starts of the loader differ"));
    }
    let mut out = String::new();
    for (index, (alias, emoji)) in rows.iter().enumerate() {
        let flag = if first.get(index) == Some(&true) {
            '+'
        } else {
            '-'
        };
        out.push(flag);
        out.push_str(alias);
        out.push('\t');
        out.push_str(emoji);
        out.push('\n');
    }
    Ok(out.into_bytes())
}

/// Packs the HTML named entity table as NUL-delimited UTF-8 pairs `{name}\0{value}\0`.
fn pack_entities() -> io::Result<Vec<u8>> {
    use entity_tables::{ENTITIES, ENTITIES_TEXT};
    let mut out = String::new();
    for &(name, value) in &ENTITIES {
        let name = packed::text(ENTITIES_TEXT, name).ok_or_else(|| invalid("ENTITIES"))?;
        let value = packed::text(ENTITIES_TEXT, value).ok_or_else(|| invalid("ENTITIES"))?;
        if name.is_empty() || name.contains('\0') || value.contains('\0') {
            return Err(invalid("ENTITIES"));
        }
        out.push_str(name);
        out.push('\0');
        out.push_str(value);
        out.push('\0');
    }
    Ok(out.into_bytes())
}

fn compress(raw: &[u8]) -> io::Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(raw)?;
    encoder.finish()
}

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=data/nfc_tables.rs");
    println!("cargo:rerun-if-changed=data/emoji_tables.rs");
    println!("cargo:rerun-if-changed=data/entity_tables.rs");
    let out_dir = PathBuf::from(
        env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR is missing"))?,
    );
    fs::write(out_dir.join("nfc.zlib"), compress(&pack_nfc()?)?)?;
    fs::write(out_dir.join("emoji.zlib"), compress(&pack_emoji()?)?)?;
    fs::write(out_dir.join("entities.zlib"), compress(&pack_entities()?)?)?;
    Ok(())
}
