//! Compresses the table of typst symbol and emoji names.

#![forbid(unsafe_code)]

use std::{
    env,
    fs::File,
    io::{self, Write},
    path::PathBuf,
};

use flate2::{Compression, write::ZlibEncoder};

#[path = "data/symbols.rs"]
mod table;

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=data/symbols.rs");
    let out =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("Missing OUT_DIR"))?);
    let mut encoder =
        ZlibEncoder::new(File::create(out.join("symbols.zlib"))?, Compression::best());
    let text = table::SYMBOL_TEXT;
    let len = u16::try_from(text.len()).map_err(io::Error::other)?;
    encoder.write_all(&len.to_le_bytes())?;
    encoder.write_all(text.as_bytes())?;
    for &((a, b), (c, d)) in &table::SYMBOLS {
        for offset in [a, b, c, d] {
            encoder.write_all(&offset.to_le_bytes())?;
        }
    }
    encoder.finish()?;
    Ok(())
}
