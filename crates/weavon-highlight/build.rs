//! Builds the lookup indexes for the bundled XML and clean-room syntax
//! definitions, and compresses each definition into its own zlib stream so
//! that the crate decompresses only the definitions that a run uses.

use std::collections::BTreeMap;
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

#[expect(
    dead_code,
    reason = "The build script shares TokenType definitions with the library."
)]
#[path = "src/token.rs"]
mod token;

mod syntax {
    pub(crate) use super::clean_defs::CleanSyntax as Syntax;
}

mod clean_defs;

fn compress_bytes(blob: &mut Vec<u8>, data: &[u8]) -> io::Result<()> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(data)?;
    blob.extend(encoder.finish()?);
    Ok(())
}

fn short_name(path: &str) -> String {
    let filename = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = filename.rsplit_once('.').map_or(filename, |(stem, _)| stem);
    let chars: Vec<char> = stem.chars().collect();
    let mut camel = String::new();
    let mut i = 0;
    while let Some(&d) = chars.get(i) {
        match chars.get(i + 1) {
            Some(&c) if !d.is_alphanumeric() => {
                camel.extend(c.to_uppercase());
                i += 2;
            }
            _ => {
                camel.push(d);
                i += 1;
            }
        }
    }
    let mut it = camel.chars();
    match it.next() {
        Some(first) => first.to_uppercase().chain(it).collect(),
        None => String::new(),
    }
}

fn split_extensions(patterns: &str) -> Vec<&str> {
    patterns
        .split(|c: char| c == ';' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .collect()
}

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=data/syntax-definitions.txt");
    println!("cargo:rerun-if-changed=clean_defs/java_classes.txt");
    println!("cargo:rerun-if-changed=src/xml.rs");
    println!("cargo:rerun-if-changed=src/token.rs");
    let manifest = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR")
            .ok_or_else(|| io::Error::other("CARGO_MANIFEST_DIR is missing"))?,
    );
    let out_dir = PathBuf::from(
        env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR is missing"))?,
    );

    // Track all built-in definitions keyed by full syntax name (exact BTreeMap
    // ordering; a clean-room definition replaces an XML definition of the same name).
    struct BuiltinEntry {
        short_name: String,
        extensions: Vec<String>,
        is_clean: bool,
        index: usize,
    }
    let mut builtins: BTreeMap<String, BuiltinEntry> = BTreeMap::new();

    // 1. Embedded XML syntax definitions.
    let source = fs::read_to_string(manifest.join("data/syntax-definitions.txt"))?;
    let mut output = BufWriter::new(File::create(out_dir.join("syntax-index.rs"))?);
    let mut blob = Vec::new();
    let mut xml_idx = 0usize;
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
        let name = root.attr("name");
        let ext_raw = root.attr("extensions");
        let start = blob.len();
        compress_bytes(&mut blob, text.as_bytes())?;
        writeln!(
            output,
            "XmlMetadata {{ path: {path:?}, name: {name:?}, range: {start}..{}, len: {} }},",
            blob.len(),
            text.len(),
        )?;
        builtins.insert(
            name.to_string(),
            BuiltinEntry {
                short_name: short_name(path),
                extensions: split_extensions(ext_raw)
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
                is_clean: false,
                index: xml_idx,
            },
        );
        xml_idx += 1;
    }
    writeln!(output, "]")?;
    output.flush()?;
    fs::write(out_dir.join("syntax-definitions.zlib"), &blob)?;

    // 2. Clean-room syntax definitions.
    let mut clean_index = BufWriter::new(File::create(out_dir.join("clean-index.rs"))?);
    let mut clean_blob = Vec::new();
    writeln!(clean_index, "[")?;
    for (clean_idx, &(language, build)) in clean_defs::DEFINITIONS.iter().enumerate() {
        let encoded = build().encode();
        let start = clean_blob.len();
        compress_bytes(&mut clean_blob, &encoded)?;
        writeln!(
            clean_index,
            "CleanMetadata {{ name: {:?}, short_name: {:?}, extensions: &{:?}, range: {start}..{}, len: {} }},",
            language.name,
            language.short_name,
            language.extensions,
            clean_blob.len(),
            encoded.len(),
        )?;
        builtins.insert(
            language.name.to_string(),
            BuiltinEntry {
                short_name: language.short_name.to_string(),
                extensions: language
                    .extensions
                    .iter()
                    .map(|e| (*e).to_string())
                    .collect(),
                is_clean: true,
                index: clean_idx,
            },
        );
    }
    writeln!(clean_index, "]")?;
    clean_index.flush()?;
    fs::write(out_dir.join("clean-syntaxes.zlib"), &clean_blob)?;

    // 3. Unified sorted built-in lookup index (zero runtime allocation).
    let mut builtin_index = BufWriter::new(File::create(out_dir.join("builtin-index.rs"))?);
    writeln!(builtin_index, "[")?;
    for (name, entry) in &builtins {
        let source_expr = if entry.is_clean {
            format!("BuiltinSource::Clean({})", entry.index)
        } else {
            format!("BuiltinSource::Xml({})", entry.index)
        };
        let ext_refs: Vec<&str> = entry.extensions.iter().map(String::as_str).collect();
        writeln!(
            builtin_index,
            "BuiltinMeta {{ name: {name:?}, short_name: {:?}, extensions: &{ext_refs:?}, source: {source_expr} }},",
            entry.short_name,
        )?;
    }
    writeln!(builtin_index, "]")?;
    builtin_index.flush()?;
    Ok(())
}
