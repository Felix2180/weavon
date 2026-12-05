//! Packs the bundled syntax definitions and their lookup index.

use std::collections::BTreeMap;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::path::PathBuf;

use flate2::Compression;
use flate2::write::ZlibEncoder;

#[expect(
    dead_code,
    reason = "The build script uses only part of the XML parser."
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

/// Writes XML text without changing the parsed value.
fn xml_text(out: &mut String, text: &str, attribute: bool) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\t' if attribute => out.push_str("&#9;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(c),
        }
    }
}

fn xml_space(text: &str) -> bool {
    text.bytes()
        .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
}

fn compact_xml(out: &mut String, element: &xml::Element, preserve_space: bool) {
    let preserve_space = match element.attr("xml:space") {
        "preserve" => true,
        "default" => false,
        _ => preserve_space,
    };
    out.push('<');
    out.push_str(&element.name);
    for (key, value) in &element.attrs {
        out.push(' ');
        out.push_str(key);
        out.push_str("=\"");
        xml_text(out, value, true);
        out.push('"');
    }
    if element.children.is_empty() {
        out.push_str("/>");
        return;
    }
    out.push('>');
    let indentation = !preserve_space
        && element.child_elements().next().is_some()
        && element.children.iter().all(|child| match child {
            xml::Node::Element(_) => true,
            xml::Node::Text(text) => xml_space(text),
        });
    for child in &element.children {
        match child {
            xml::Node::Element(child) => compact_xml(out, child, preserve_space),
            xml::Node::Text(text) if !indentation => xml_text(out, text, false),
            xml::Node::Text(_) => {}
        }
    }
    out.push_str("</");
    out.push_str(&element.name);
    out.push('>');
}

#[derive(Default)]
struct StringPool(String);

impl StringPool {
    fn intern(&mut self, text: &str) -> io::Result<(u16, u16)> {
        let start = self.0.find(text).unwrap_or_else(|| {
            let start = self.0.len();
            self.0.push_str(text);
            start
        });
        let end = start + text.len();
        Ok((
            u16::try_from(start).map_err(io::Error::other)?,
            u16::try_from(end).map_err(io::Error::other)?,
        ))
    }
}

#[derive(Default)]
struct Blob {
    compressed: Vec<u8>,
    raw: Vec<u8>,
    items: usize,
    ends: Vec<u32>,
}

impl Blob {
    fn add(&mut self, bytes: &[u8]) -> io::Result<(u16, u32, u32)> {
        const MAX_ITEMS: usize = 64;
        const MAX_BYTES: usize = 512 * 1024;
        if self.items == MAX_ITEMS || (self.items != 0 && self.raw.len() + bytes.len() > MAX_BYTES)
        {
            self.flush()?;
        }
        let group = u16::try_from(self.ends.len()).map_err(io::Error::other)?;
        let start = u32::try_from(self.raw.len()).map_err(io::Error::other)?;
        let len = u32::try_from(bytes.len()).map_err(io::Error::other)?;
        self.raw.extend(bytes);
        self.items += 1;
        Ok((group, start, len))
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.items != 0 {
            let mut encoder = ZlibEncoder::new(&mut self.compressed, Compression::best());
            encoder.write_all(&self.raw)?;
            encoder.finish()?;
            self.ends
                .push(u32::try_from(self.compressed.len()).map_err(io::Error::other)?);
            self.raw.clear();
            self.items = 0;
        }
        Ok(())
    }

    fn write(&mut self, path: PathBuf) -> io::Result<()> {
        self.flush()?;
        fs::write(path, &self.compressed)
    }
}

struct Definition<'a> {
    name: &'a str,
    short_name: &'a str,
    extensions: &'a str,
    path: &'a str,
    bytes: &'a [u8],
}

fn add_definition(
    strings: &mut StringPool,
    builtins: &mut BTreeMap<String, (String, String)>,
    blob: &mut Blob,
    definition: Definition<'_>,
) -> io::Result<()> {
    let name = strings.intern(definition.name)?;
    let short_name = strings.intern(definition.short_name)?;
    let extensions = strings.intern(definition.extensions)?;
    let path = strings.intern(definition.path)?;
    let (group, start, len) = blob.add(definition.bytes)?;
    let meta = format!(
        "BuiltinMeta {{ name: {name:?}, short_name: {short_name:?}, extensions: {extensions:?}, path: {path:?}, group: {group}, start: {start}, len: {len} }},"
    );
    builtins.insert(
        definition.name.to_owned(),
        (meta, definition.short_name.to_owned()),
    );
    Ok(())
}

/// The indexes of `keys` sorted by the lower case of the key, then by index.
fn lower_case_order(keys: &[&str]) -> Vec<usize> {
    let mut order: Vec<(String, usize)> = keys
        .iter()
        .enumerate()
        .map(|(i, key)| (key.to_lowercase(), i))
        .collect();
    order.sort();
    order.into_iter().map(|(_, i)| i).collect()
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

    let mut strings = StringPool::default();
    let mut builtins = BTreeMap::new();
    let mut xml_blob = Blob::default();
    let source = fs::read_to_string(manifest.join("data/syntax-definitions.txt"))?;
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
        let extensions = root
            .attr("extensions")
            .split(|c: char| c == ';' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\0");
        let mut compact = String::new();
        compact_xml(&mut compact, &root, false);
        add_definition(
            &mut strings,
            &mut builtins,
            &mut xml_blob,
            Definition {
                name: root.attr("name"),
                short_name: &short_name(path),
                extensions: &extensions,
                path,
                bytes: compact.as_bytes(),
            },
        )?;
    }
    xml_blob.write(out_dir.join("syntax-definitions.zlib"))?;

    let mut clean_blob = Blob::default();
    for &(language, build) in clean_defs::DEFINITIONS {
        add_definition(
            &mut strings,
            &mut builtins,
            &mut clean_blob,
            Definition {
                name: language.name,
                short_name: language.short_name,
                extensions: &language.extensions.join("\0"),
                path: "",
                bytes: &build().encode(),
            },
        )?;
    }
    clean_blob.write(out_dir.join("clean-syntaxes.zlib"))?;

    let mut index = String::new();
    writeln!(index, "const INDEX_TEXT: &str = {:?};", strings.0).map_err(io::Error::other)?;
    writeln!(index, "const XML_ENDS: &[u32] = &{:?};", xml_blob.ends).map_err(io::Error::other)?;
    writeln!(index, "const CLEAN_ENDS: &[u32] = &{:?};", clean_blob.ends)
        .map_err(io::Error::other)?;
    writeln!(index, "const BUILTIN_INDEX: &[BuiltinMeta] = &[").map_err(io::Error::other)?;
    for (entry, _) in builtins.values() {
        writeln!(index, "    {entry}").map_err(io::Error::other)?;
    }
    writeln!(index, "];").map_err(io::Error::other)?;
    // The indexes of `BUILTIN_INDEX` in the order of the lower-case names,
    // and of the lower-case short names. Equal names keep the index order.
    let names: Vec<&str> = builtins.keys().map(String::as_str).collect();
    let short_names: Vec<&str> = builtins.values().map(|(_, short)| short.as_str()).collect();
    let by_name = lower_case_order(&names);
    let by_short_name = lower_case_order(&short_names);
    writeln!(index, "const BY_NAME: &[u16] = &{by_name:?};").map_err(io::Error::other)?;
    writeln!(index, "const BY_SHORT_NAME: &[u16] = &{by_short_name:?};")
        .map_err(io::Error::other)?;
    fs::write(out_dir.join("syntax-index.rs"), index)
}
