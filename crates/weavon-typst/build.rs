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
    let mut out_text = String::new();
    for &((a, b), (c, d)) in &table::SYMBOLS {
        let name = text
            .get(usize::from(a)..usize::from(b))
            .ok_or_else(|| io::Error::other("invalid symbol name span"))?;
        let sym = text
            .get(usize::from(c)..usize::from(d))
            .ok_or_else(|| io::Error::other("invalid symbol value span"))?;
        if name.contains(['\t', '\n']) || sym.contains(['\t', '\n']) {
            return Err(io::Error::other("symbol entry contains delimiter"));
        }
        out_text.push_str(name);
        out_text.push('\t');
        out_text.push_str(sym);
        out_text.push('\n');
    }
    let _ = u16::try_from(out_text.len()).map_err(io::Error::other)?;
    encoder.write_all(out_text.as_bytes())?;
    encoder.finish()?;
    Ok(())
}
