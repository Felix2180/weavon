//! Compresses the collation table `src/collate/ducet.bin` into
//! `$OUT_DIR/ducet.zlib`. The crate decompresses it when it first sorts.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

use flate2::Compression;
use flate2::write::ZlibEncoder;

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=src/collate/ducet.bin");
    let manifest = env::var_os("CARGO_MANIFEST_DIR")
        .ok_or_else(|| io::Error::other("CARGO_MANIFEST_DIR is missing"))?;
    let data = fs::read(PathBuf::from(manifest).join("src/collate/ducet.bin"))?;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&data)?;
    let out = env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR is missing"))?;
    fs::write(PathBuf::from(out).join("ducet.zlib"), encoder.finish()?)
}
