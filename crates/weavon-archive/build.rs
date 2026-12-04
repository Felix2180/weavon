//! Compresses the table of mime types by file extension.

#![forbid(unsafe_code)]

use std::{
    env,
    fs::File,
    io::{self, Write},
    path::PathBuf,
};

use flate2::{Compression, write::ZlibEncoder};

#[path = "data/mime.rs"]
mod table;

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=data/mime.rs");
    let out =
        PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("Missing OUT_DIR"))?);
    let mut encoder = ZlibEncoder::new(File::create(out.join("mime.zlib"))?, Compression::best());
    let text = table::MIME_TEXT;
    let mut out_text = String::new();
    for &((a, b), (c, d)) in &table::MIME_TYPES {
        let ext = text
            .get(usize::from(a)..usize::from(b))
            .ok_or_else(|| io::Error::other("invalid mime extension span"))?;
        let mime = text
            .get(usize::from(c)..usize::from(d))
            .ok_or_else(|| io::Error::other("invalid mime type span"))?;
        if ext.contains(['\t', '\n']) || mime.contains(['\t', '\n']) {
            return Err(io::Error::other("mime entry contains delimiter"));
        }
        out_text.push_str(ext);
        out_text.push('\t');
        out_text.push_str(mime);
        out_text.push('\n');
    }
    let _ = u16::try_from(out_text.len()).map_err(io::Error::other)?;
    encoder.write_all(out_text.as_bytes())?;
    encoder.finish()?;
    Ok(())
}
