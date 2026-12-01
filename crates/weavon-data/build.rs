//! Compresses the embedded data files. Each file is one zlib stream in
//! `$OUT_DIR/data.zlib`; `$OUT_DIR/data-index.rs` gives the place of each
//! stream. The crate decompresses a file when a caller first asks for it.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::path::PathBuf;

use flate2::Compression;
use flate2::write::ZlibEncoder;

/// The files that only the crate reads, with the name of the constant that
/// holds their slot.
const PRIVATE: &[(&str, &str)] = &[
    ("babel_aliases.tsv", "BABEL_ALIASES"),
    ("csl/locales.tsv", "CSL_LOCALES"),
    ("csl/terms.tsv", "CSL_TERMS"),
    ("terms.tsv", "TERMS"),
];

fn main() -> io::Result<()> {
    let manifest = env::var_os("CARGO_MANIFEST_DIR")
        .ok_or_else(|| io::Error::other("CARGO_MANIFEST_DIR is missing"))?;
    let data = PathBuf::from(manifest).join("data");
    println!("cargo:rerun-if-changed=data");
    // The files that `data_file` gives: the templates and dzslides.
    let mut public = vec!["dzslides/template.html".to_string()];
    for entry in fs::read_dir(data.join("templates"))? {
        let name = entry?
            .file_name()
            .into_string()
            .map_err(|name| io::Error::other(format!("template name is not UTF-8: {name:?}")))?;
        if !name.starts_with('.') {
            public.push(format!("templates/{name}"));
        }
    }
    public.sort();
    let private = PRIVATE.iter().map(|(path, _)| (*path).to_string());
    let mut blob = Vec::new();
    let mut slots = String::new();
    let paths: Vec<String> = public.iter().cloned().chain(private).collect();
    for path in &paths {
        println!("cargo:rerun-if-changed=data/{path}");
        let text = fs::read_to_string(data.join(path))?;
        let start = blob.len();
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(text.as_bytes())?;
        blob.extend(encoder.finish()?);
        writeln!(slots, "    ({start}, {}, {}),", blob.len(), text.len())
            .map_err(io::Error::other)?;
    }
    let mut index = String::new();
    let fmt = io::Error::other;
    writeln!(index, "/// The number of embedded files.").map_err(fmt)?;
    writeln!(index, "const COUNT: usize = {};", paths.len()).map_err(fmt)?;
    writeln!(
        index,
        "/// The path of each public file and its slot, sorted by path."
    )
    .map_err(fmt)?;
    writeln!(index, "pub(crate) static FILES: &[(&str, usize)] = &[").map_err(fmt)?;
    for (slot, path) in public.iter().enumerate() {
        writeln!(index, "    ({path:?}, {slot}),").map_err(fmt)?;
    }
    writeln!(index, "];").map_err(fmt)?;
    for (offset, (path, name)) in PRIVATE.iter().enumerate() {
        writeln!(index, "/// The slot of `data/{path}`.").map_err(fmt)?;
        writeln!(
            index,
            "pub(crate) const {name}: usize = {};",
            public.len() + offset
        )
        .map_err(fmt)?;
    }
    writeln!(
        index,
        "/// The start and end of each stream in the blob, and the length of the text."
    )
    .map_err(fmt)?;
    writeln!(
        index,
        "static SLOTS: [(usize, usize, usize); COUNT] = [\n{slots}];"
    )
    .map_err(fmt)?;
    let out = PathBuf::from(
        env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR is missing"))?,
    );
    fs::write(out.join("data.zlib"), &blob)?;
    fs::write(out.join("data-index.rs"), index)
}
