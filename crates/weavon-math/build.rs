//! Compresses the math symbol tables.

#![forbid(unsafe_code)]

use std::{
    env,
    io::{self, Write},
    path::PathBuf,
};

#[path = "src/class.rs"]
mod class;
#[path = "data/format_symbols.rs"]
mod format_symbols;
#[path = "data/symbols.rs"]
mod table;
#[path = "data/unprintable.rs"]
mod unprintable;

fn write_varint(out: &mut impl Write, mut value: u32) -> io::Result<()> {
    while value >= 0x80 {
        out.write_all(&[(value as u8) | 0x80])?;
        value >>= 7;
    }
    out.write_all(&[value as u8])
}

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=data/format_symbols.rs");
    println!("cargo:rerun-if-changed=data/symbols.rs");
    println!("cargo:rerun-if-changed=data/unprintable.rs");
    println!("cargo:rerun-if-changed=src/class.rs");
    let out =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("Missing OUT_DIR"))?);
    let mut raw = Vec::new();
    write_len(&mut raw, table::SYMBOL_TEXT.len())?;
    raw.write_all(table::SYMBOL_TEXT.as_bytes())?;
    write_rows(
        &mut raw,
        &table::SYMBOLS,
        |out, (name, class, mathml, inline)| {
            write_span(out, name)?;
            write_class(out, class)?;
            write_span(out, mathml)?;
            write_span(out, inline)
        },
    )?;
    write_rows(&mut raw, &table::CHARS, |out, (c, class)| {
        out.write_all(&u32::from(c).to_le_bytes())?;
        write_class(out, class)
    })?;
    write_rows(&mut raw, &table::VARIANT_CHARS, |out, (plain, styled)| {
        out.write_all(&u32::from(plain).to_le_bytes())?;
        out.write_all(&u32::from(styled).to_le_bytes())
    })?;
    for rows in [&table::VARIANTS[..], &table::NEGATIONS] {
        write_rows(&mut raw, rows, |out, (first, second)| {
            write_span(out, first)?;
            write_span(out, second)
        })?;
    }
    for rows in [
        &table::ACCENT_SYMBOLS[..],
        &table::DELIMITERS,
        &table::SIZED,
    ] {
        write_rows(&mut raw, rows, write_span)?;
    }
    write_len(&mut raw, unprintable::UNPRINTABLE.len())?;
    let mut prev = 0u32;
    for &(start, end) in unprintable::UNPRINTABLE {
        let gap = start
            .checked_sub(prev)
            .ok_or_else(|| io::Error::other("UNPRINTABLE ranges out of order"))?;
        let span = end
            .checked_sub(start)
            .ok_or_else(|| io::Error::other("UNPRINTABLE range inverted"))?;
        write_varint(&mut raw, gap)?;
        write_varint(&mut raw, span)?;
        prev = end;
    }
    let mut extra_text = String::new();
    let mut intern = |s: &str| -> io::Result<(u16, u16)> {
        if let Some(pos) = extra_text.find(s) {
            let start = u16::try_from(pos).map_err(io::Error::other)?;
            let end = u16::try_from(pos + s.len()).map_err(io::Error::other)?;
            return Ok((start, end));
        }
        let start = u16::try_from(extra_text.len()).map_err(io::Error::other)?;
        extra_text.push_str(s);
        let end = u16::try_from(extra_text.len()).map_err(io::Error::other)?;
        Ok((start, end))
    };
    type SpanPair = ((u16, u16), (u16, u16));
    let mut format_tables: [Vec<SpanPair>; 3] = Default::default();
    for (slot, rows) in format_tables.iter_mut().zip([
        format_symbols::TYPST,
        format_symbols::EQN,
        format_symbols::STARMATH,
    ]) {
        let mut sorted: Vec<(&str, &str)> = rows.to_vec();
        sorted.sort_by(|a, b| a.0.cmp(b.0));
        for (k, v) in sorted {
            let ks = intern(k)?;
            let vs = intern(v)?;
            slot.push((ks, vs));
        }
    }
    write_len(&mut raw, extra_text.len())?;
    raw.write_all(extra_text.as_bytes())?;
    for rows in &format_tables {
        write_rows(&mut raw, rows, |out, (first, second)| {
            write_span(out, first)?;
            write_span(out, second)
        })?;
    }
    std::fs::write(out.join("symbols.zlib"), weavon_buildutil::zlib(&raw)?)?;
    Ok(())
}

fn write_len(out: &mut impl Write, len: usize) -> io::Result<()> {
    let len = u16::try_from(len).map_err(io::Error::other)?;
    out.write_all(&len.to_le_bytes())
}

fn write_rows<W: Write, T: Copy>(
    out: &mut W,
    rows: &[T],
    write: impl Fn(&mut W, T) -> io::Result<()>,
) -> io::Result<()> {
    write_len(out, rows.len())?;
    for &row in rows {
        write(out, row)?;
    }
    Ok(())
}

fn write_span(out: &mut impl Write, (start, end): (u16, u16)) -> io::Result<()> {
    out.write_all(&start.to_le_bytes())?;
    out.write_all(&end.to_le_bytes())
}

fn write_class(out: &mut impl Write, class: class::Class) -> io::Result<()> {
    let tag = class::Class::ALL
        .iter()
        .position(|&kind| kind == class)
        .and_then(|position| u8::try_from(position).ok())
        .ok_or_else(|| io::Error::other("Invalid math symbol class"))?;
    out.write_all(&[tag])
}
