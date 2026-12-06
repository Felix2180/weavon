//! Compresses the cold lookup tables and MIME table for `weavon-archive` into
//! a single Zopfli-compressed zlib bundle.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::path::PathBuf;
use std::{env, fs, io};

#[path = "data/mime.rs"]
mod mime_table;

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=data/mime.rs");
    println!("cargo:rerun-if-changed=cold_tables");

    let manifest = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR")
            .ok_or_else(|| io::Error::other("CARGO_MANIFEST_DIR is missing"))?,
    );
    let out = PathBuf::from(
        env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR is missing"))?,
    );
    let dir = manifest.join("cold_tables");
    let mut names: Vec<String> = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| io::Error::other("non-UTF-8 cold_tables file name"))?;
        if !name.starts_with('.') && name.ends_with(".txt") {
            println!("cargo:rerun-if-changed=cold_tables/{name}");
            names.push(name);
        }
    }
    names.sort();

    let mut raw = Vec::new();
    let mut index = String::new();
    let mut slots = String::new();
    let mut next_id = 0usize;

    for name in &names {
        let stem = name.strip_suffix(".txt").unwrap_or(name);
        let const_name = stem.to_ascii_uppercase();
        let text = fs::read_to_string(dir.join(name))?.replace("\r\n", "\n");
        let start = raw.len();
        raw.extend_from_slice(text.as_bytes());
        let end = raw.len();
        let _ = writeln!(index, "pub(crate) const {const_name}: usize = {next_id};");
        let _ = writeln!(slots, "    ({start}, {end}),");
        next_id += 1;
    }

    let text = mime_table::MIME_TEXT;
    let mut mime_out = String::new();
    for &((a, b), (c, d)) in &mime_table::MIME_TYPES {
        let ext = text
            .get(usize::from(a)..usize::from(b))
            .ok_or_else(|| io::Error::other("invalid mime extension span"))?;
        let mime = text
            .get(usize::from(c)..usize::from(d))
            .ok_or_else(|| io::Error::other("invalid mime type span"))?;
        if ext.contains(['\t', '\n']) || mime.contains(['\t', '\n']) {
            return Err(io::Error::other("mime entry contains delimiter"));
        }
        mime_out.push_str(ext);
        mime_out.push('\t');
        mime_out.push_str(mime);
        mime_out.push('\n');
    }
    let _ = u16::try_from(mime_out.len()).map_err(io::Error::other)?;
    let start = raw.len();
    raw.extend_from_slice(mime_out.as_bytes());
    let end = raw.len();
    let _ = writeln!(index, "pub(crate) const MIME_TYPES: usize = {next_id};");
    let _ = writeln!(slots, "    ({start}, {end}),");

    let _ = writeln!(index, "const UNCOMPRESSED_LEN: usize = {};", raw.len());
    let _ = writeln!(index, "static SLOTS: &[(u32, u32)] = &[\n{slots}];");

    let compressed = weavon_buildutil::zlib(&raw)?;
    fs::write(out.join("cold-tables.zlib"), &compressed)?;
    fs::write(out.join("cold-tables.rs"), &index)?;
    Ok(())
}
