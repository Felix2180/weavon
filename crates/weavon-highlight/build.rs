//! Builds the lookup index for the bundled syntax definitions, and
//! compresses the bundled data. Each syntax definition is one zlib stream,
//! so that the crate decompresses only the definitions that a run uses.

use std::env;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;

use flate2::Compression;
use flate2::write::ZlibEncoder;

#[expect(
    dead_code,
    reason = "The build script uses the XML parser and reads only root attributes."
)]
#[path = "src/xml.rs"]
mod xml;

fn compress(blob: &mut Vec<u8>, text: &str) -> io::Result<()> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(text.as_bytes())?;
    blob.extend(encoder.finish()?);
    Ok(())
}

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=data/syntax-definitions.txt");
    println!("cargo:rerun-if-changed=src/clean/java_classes.txt");
    println!("cargo:rerun-if-changed=src/xml.rs");
    let manifest = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR")
            .ok_or_else(|| io::Error::other("CARGO_MANIFEST_DIR is missing"))?,
    );
    let source = fs::read_to_string(manifest.join("data/syntax-definitions.txt"))?;
    let out_dir = PathBuf::from(
        env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR is missing"))?,
    );
    let mut output = BufWriter::new(File::create(out_dir.join("syntax-index.rs"))?);
    let mut blob = Vec::new();
    writeln!(output, "[")?;
    for part in source.split('\u{c}') {
        let Some((path, text)) = part.split_once('\n') else {
            continue;
        };
        let root = xml::parse_definition(text)
            .map_err(|error| io::Error::other(format!("{path}: {error}")))?;
        if root.name != "language" {
            return Err(io::Error::other(format!(
                "{path}: expected a language element"
            )));
        }
        let start = blob.len();
        compress(&mut blob, text)?;
        writeln!(
            output,
            "XmlMetadata {{ path: {path:?}, name: {:?}, extensions: {:?}, range: {start}..{}, len: {} }},",
            root.attr("name"),
            root.attr("extensions"),
            blob.len(),
            text.len(),
        )?;
    }
    writeln!(output, "]")?;
    output.flush()?;
    fs::write(out_dir.join("syntax-definitions.zlib"), &blob)?;
    let classes = fs::read_to_string(manifest.join("src/clean/java_classes.txt"))?;
    let mut blob = Vec::new();
    compress(&mut blob, &classes)?;
    fs::write(out_dir.join("java-classes.zlib"), &blob)
}
