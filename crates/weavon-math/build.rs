//! Compresses the math symbol tables using columnar and delta encoding.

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

type Span = (u16, u16);

fn write_varint(out: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        out.push(((value as u8) & 0x7F) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn write_zigzag(out: &mut Vec<u8>, value: i64) -> io::Result<()> {
    let zz = if value >= 0 {
        (value as u64) << 1
    } else {
        ((-value) as u64)
            .checked_shl(1)
            .and_then(|v| v.checked_sub(1))
            .ok_or_else(|| io::Error::other("zigzag overflow"))?
    };
    let zz32 = u32::try_from(zz).map_err(io::Error::other)?;
    write_varint(out, zz32);
    Ok(())
}

fn write_usize(out: &mut Vec<u8>, value: usize) -> io::Result<()> {
    write_varint(out, u32::try_from(value).map_err(io::Error::other)?);
    Ok(())
}

/// Encodes a slice of `(start, end)` spans in three columns:
/// low bytes of `start`, high bytes of `start`, and varint lengths (`end - start`).
fn write_spans_col(out: &mut Vec<u8>, spans: &[Span]) -> io::Result<()> {
    write_usize(out, spans.len())?;
    for &(start, _) in spans {
        out.push((start & 0xFF) as u8);
    }
    for &(start, _) in spans {
        out.push((start >> 8) as u8);
    }
    for &(start, end) in spans {
        let len = end
            .checked_sub(start)
            .ok_or_else(|| io::Error::other("inverted math span"))?;
        write_varint(out, u32::from(len));
    }
    Ok(())
}

fn class_tag(class: class::Class) -> io::Result<u8> {
    class::Class::ALL
        .iter()
        .position(|&kind| kind == class)
        .and_then(|position| u8::try_from(position).ok())
        .ok_or_else(|| io::Error::other("Invalid math symbol class"))
}

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=data/format_symbols.rs");
    println!("cargo:rerun-if-changed=data/symbols.rs");
    println!("cargo:rerun-if-changed=data/unprintable.rs");
    println!("cargo:rerun-if-changed=src/class.rs");
    let out =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("Missing OUT_DIR"))?);
    let mut raw = Vec::new();

    // 1. Primary symbol string pool.
    write_usize(&mut raw, table::SYMBOL_TEXT.len())?;
    raw.write_all(table::SYMBOL_TEXT.as_bytes())?;

    // 2. SYMBOLS: bit 7 of class byte marks `inline == mathml` (530 of 533 rows).
    write_usize(&mut raw, table::SYMBOLS.len())?;
    let mut sym_names = Vec::with_capacity(table::SYMBOLS.len());
    let mut sym_mathml = Vec::with_capacity(table::SYMBOLS.len());
    let mut sym_inline_diff = Vec::new();
    for &(name, class, mathml, inline) in &table::SYMBOLS {
        let same = inline == mathml;
        raw.push(class_tag(class)? | if same { 0x80 } else { 0 });
        sym_names.push(name);
        sym_mathml.push(mathml);
        if !same {
            sym_inline_diff.push(inline);
        }
    }
    write_spans_col(&mut raw, &sym_names)?;
    write_spans_col(&mut raw, &sym_mathml)?;
    write_spans_col(&mut raw, &sym_inline_diff)?;

    // 3. CHARS: sorted by Unicode scalar -> delta varints + class column.
    write_usize(&mut raw, table::CHARS.len())?;
    let mut prev_c = 0u32;
    for &(c, _) in &table::CHARS {
        let code = u32::from(c);
        let delta = code
            .checked_sub(prev_c)
            .ok_or_else(|| io::Error::other("CHARS out of order"))?;
        write_varint(&mut raw, delta);
        prev_c = code;
    }
    for &(_, class) in &table::CHARS {
        raw.push(class_tag(class)?);
    }

    // 4. VARIANT_CHARS: split plain/styled columns with zigzag delta coding.
    write_usize(&mut raw, table::VARIANT_CHARS.len())?;
    let mut prev_a = 0i64;
    for &(plain, _) in &table::VARIANT_CHARS {
        let v = i64::from(u32::from(plain));
        write_zigzag(&mut raw, v - prev_a)?;
        prev_a = v;
    }
    let mut prev_b = 0i64;
    for &(_, styled) in &table::VARIANT_CHARS {
        let v = i64::from(u32::from(styled));
        write_zigzag(&mut raw, v - prev_b)?;
        prev_b = v;
    }

    // 5. Pair tables (VARIANTS, NEGATIONS) and single-span tables.
    for rows in [&table::VARIANTS[..], &table::NEGATIONS] {
        let firsts: Vec<Span> = rows.iter().map(|&(a, _)| a).collect();
        let seconds: Vec<Span> = rows.iter().map(|&(_, b)| b).collect();
        write_spans_col(&mut raw, &firsts)?;
        write_spans_col(&mut raw, &seconds)?;
    }
    for rows in [
        &table::ACCENT_SYMBOLS[..],
        &table::DELIMITERS,
        &table::SIZED,
    ] {
        write_spans_col(&mut raw, rows)?;
    }

    // 6. UNPRINTABLE ranges (already gap+span varint encoded).
    write_usize(&mut raw, unprintable::UNPRINTABLE.len())?;
    let mut prev = 0u32;
    for &(start, end) in unprintable::UNPRINTABLE {
        let gap = start
            .checked_sub(prev)
            .ok_or_else(|| io::Error::other("UNPRINTABLE ranges out of order"))?;
        let span = end
            .checked_sub(start)
            .ok_or_else(|| io::Error::other("UNPRINTABLE range inverted"))?;
        write_varint(&mut raw, gap);
        write_varint(&mut raw, span);
        prev = end;
    }

    // 7. Format symbol tables (TYPST, EQN, STARMATH): sorted NUL-separated `key\0val\0`.
    for rows in [
        format_symbols::TYPST,
        format_symbols::EQN,
        format_symbols::STARMATH,
    ] {
        let mut sorted: Vec<(&str, &str)> = rows.to_vec();
        sorted.sort_by(|a, b| a.0.cmp(b.0));
        write_usize(&mut raw, sorted.len())?;
        for (k, v) in sorted {
            if k.as_bytes().contains(&0) || v.as_bytes().contains(&0) {
                return Err(io::Error::other("NUL byte in format symbol"));
            }
            raw.extend_from_slice(k.as_bytes());
            raw.push(0);
            raw.extend_from_slice(v.as_bytes());
            raw.push(0);
        }
    }

    std::fs::write(out.join("symbols.zlib"), weavon_buildutil::zlib(&raw)?)?;
    Ok(())
}
