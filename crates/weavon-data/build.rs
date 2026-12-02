//! Compresses the embedded data files. Each file is one zlib stream in
//! `$OUT_DIR/data.zlib`; `$OUT_DIR/data-index.rs` gives the place of each
//! stream. The crate decompresses a file when a caller first asks for it.
//!
//! The label table `terms.tsv` has one stream for each language tag, so a
//! conversion decompresses only the labels of its language. All tags have
//! the same terms in the same order, so a stream holds only the values,
//! one on each line, and the index holds the terms once.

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
    ("csl/weavon-author-date.csl", "CSL_STYLE"),
];

/// The label table: a header row, then tag, term and value.
const TERMS: &str = "terms.tsv";

/// The values of each tag of the label table, in the order of the file, and
/// the terms of the first tag.
type Labels = (Vec<(String, String)>, Vec<String>);

/// Splits the label table into the values of each tag. The build stops if
/// a tag does not have the same terms in the same order as the first tag.
fn labels(table: &str) -> io::Result<Labels> {
    let mut tags: Vec<(String, Vec<String>, String)> = Vec::new();
    for row in table.lines().skip(1) {
        let mut cells = row.split('\t');
        let (Some(tag), Some(term), Some(value), None) =
            (cells.next(), cells.next(), cells.next(), cells.next())
        else {
            return Err(io::Error::other(format!("{TERMS}: bad row {row:?}")));
        };
        match tags.last_mut() {
            Some((last, terms, values)) if last == tag => {
                terms.push(term.to_string());
                values.push('\n');
                values.push_str(value);
            }
            _ => tags.push((tag.to_string(), vec![term.to_string()], value.to_string())),
        }
    }
    let first = tags
        .first()
        .map(|(_, terms, _)| terms.clone())
        .unwrap_or_default();
    let mut lower: Vec<String> = Vec::new();
    for (tag, terms, _) in &tags {
        if *terms != first {
            return Err(io::Error::other(format!(
                "{TERMS}: the terms of {tag} differ"
            )));
        }
        lower.push(tag.to_ascii_lowercase());
    }
    lower.sort();
    if lower.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(io::Error::other(format!(
            "{TERMS}: a tag occurs in two places"
        )));
    }
    let values = tags
        .into_iter()
        .map(|(tag, _, values)| (tag, values))
        .collect();
    Ok((values, first))
}

/// Appends one zlib stream of `text` to the blob and writes its slot.
fn push_stream(blob: &mut Vec<u8>, slots: &mut String, text: &str) -> io::Result<()> {
    let start = blob.len();
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(text.as_bytes())?;
    blob.extend(encoder.finish()?);
    writeln!(slots, "    ({start}, {}, {}),", blob.len(), text.len()).map_err(io::Error::other)
}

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
        push_stream(&mut blob, &mut slots, &fs::read_to_string(data.join(path))?)?;
    }
    println!("cargo:rerun-if-changed=data/{TERMS}");
    let (values, terms) = labels(&fs::read_to_string(data.join(TERMS))?)?;
    let mut tags: Vec<(String, usize)> = Vec::new();
    for (offset, (tag, text)) in values.iter().enumerate() {
        push_stream(&mut blob, &mut slots, text)?;
        tags.push((tag.to_ascii_lowercase(), paths.len() + offset));
    }
    tags.sort();
    let mut index = String::new();
    let fmt = io::Error::other;
    let mut index_text = String::new();
    let to_u16 = |n: usize| u16::try_from(n).map_err(io::Error::other);
    let mut intern = |s: &str| -> io::Result<(u16, u16)> {
        if let Some(pos) = index_text.find(s) {
            Ok((to_u16(pos)?, to_u16(pos + s.len())?))
        } else {
            let start = to_u16(index_text.len())?;
            index_text.push_str(s);
            let end = to_u16(index_text.len())?;
            Ok((start, end))
        }
    };
    let term_spans: Vec<(u16, u16)> = terms.iter().map(|t| intern(t)).collect::<io::Result<_>>()?;
    let tag_spans: Vec<((u16, u16), usize)> = tags
        .iter()
        .map(|(tag, slot)| Ok((intern(tag)?, *slot)))
        .collect::<io::Result<_>>()?;
    let file_spans: Vec<((u16, u16), usize)> = public
        .iter()
        .enumerate()
        .map(|(slot, path)| Ok((intern(path)?, slot)))
        .collect::<io::Result<_>>()?;
    writeln!(index, "/// The number of streams.").map_err(fmt)?;
    writeln!(
        index,
        "const COUNT: usize = {};",
        paths.len() + values.len()
    )
    .map_err(fmt)?;
    writeln!(
        index,
        "/// The packed text of `TERM_NAMES`, `TERM_TAGS` and `FILES`."
    )
    .map_err(fmt)?;
    writeln!(index, "const INDEX_TEXT: &str = {index_text:?};").map_err(fmt)?;
    writeln!(
        index,
        "pub(crate) fn index_text((start, end): (u16, u16)) -> &'static str {{"
    )
    .map_err(fmt)?;
    writeln!(
        index,
        "    INDEX_TEXT.get(usize::from(start)..usize::from(end)).unwrap_or_default()"
    )
    .map_err(fmt)?;
    writeln!(index, "}}").map_err(fmt)?;
    writeln!(
        index,
        "/// The terms of the label table, in the order of each stream."
    )
    .map_err(fmt)?;
    writeln!(
        index,
        "pub(crate) static TERM_NAMES: [(u16, u16); {}] = [",
        term_spans.len()
    )
    .map_err(fmt)?;
    for (start, end) in &term_spans {
        writeln!(index, "    ({start}, {end}),").map_err(fmt)?;
    }
    writeln!(index, "];").map_err(fmt)?;
    writeln!(index, "/// The number of tags of the label table.").map_err(fmt)?;
    writeln!(index, "pub(crate) const TAG_COUNT: usize = {};", tags.len()).map_err(fmt)?;
    writeln!(
        index,
        "/// Each tag of the label table in ASCII lowercase and its slot, sorted by tag."
    )
    .map_err(fmt)?;
    writeln!(
        index,
        "pub(crate) static TERM_TAGS: [((u16, u16), usize); TAG_COUNT] = ["
    )
    .map_err(fmt)?;
    for ((start, end), slot) in &tag_spans {
        writeln!(index, "    (({start}, {end}), {slot}),").map_err(fmt)?;
    }
    writeln!(index, "];").map_err(fmt)?;
    writeln!(
        index,
        "/// The path of each public file and its slot, sorted by path."
    )
    .map_err(fmt)?;
    writeln!(
        index,
        "pub(crate) static FILES: [((u16, u16), usize); {}] = [",
        file_spans.len()
    )
    .map_err(fmt)?;
    for ((start, end), slot) in &file_spans {
        writeln!(index, "    (({start}, {end}), {slot}),").map_err(fmt)?;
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
