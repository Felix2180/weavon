//! Compresses the embedded data files in groups of up to 16 texts.
//! The index gives the compressed range of each group and the range of each
//! text in that group. The label texts store their shared term names separately.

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

/// The binary files that `fonts.rs` embeds. Each file is one zlib stream
/// named after the file.
const BINARIES: &[&str] = &[
    "fonts/arimo-regular.ttf",
    "fonts/arimo-bold.ttf",
    "fonts/cousine-regular.ttf",
    "srgb_v2.icc",
];

/// The limit for the compressed size of all binary files together.
const MAX_BINARY_BYTES: usize = 170_000;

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

/// Writes the compressed groups and the ranges of their texts.
fn compress(texts: &[(String, bool)]) -> io::Result<(Vec<u8>, String, String)> {
    const MAX_ITEMS: usize = 64;
    const MAX_BYTES: usize = 64 * 1024;
    let mut texts = texts.iter().peekable();
    let mut blob = Vec::new();
    let mut groups = String::new();
    let mut slots = String::new();
    let mut group = 0;
    while let Some((text, standalone)) = texts.next() {
        let start = blob.len();
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
        let mut end = text.len();
        encoder.write_all(text.as_bytes())?;
        writeln!(slots, "    ({group}, 0, {end}),").map_err(io::Error::other)?;
        for _ in 1..MAX_ITEMS {
            let Some((next, _)) = texts.next_if(|(next, separate)| {
                !standalone && !separate && end + next.len() <= MAX_BYTES
            }) else {
                break;
            };
            let offset = end;
            end += next.len();
            encoder.write_all(next.as_bytes())?;
            writeln!(slots, "    ({group}, {offset}, {end}),").map_err(io::Error::other)?;
        }
        blob.extend(encoder.finish()?);
        writeln!(groups, "    ({start}, {}, {end}),", blob.len()).map_err(io::Error::other)?;
        group += 1;
    }
    Ok((blob, groups, slots))
}

/// Compresses the embedded fonts and ICC profile into one solid zlib stream
/// so the Arimo regular/bold and Cousine TrueType tables share dictionary hits.
/// The build stops if the compressed size is above `MAX_BINARY_BYTES`.
fn compress_binaries(data: &std::path::Path, out: &std::path::Path) -> io::Result<()> {
    let mut bundle = Vec::new();
    for path in BINARIES {
        println!("cargo:rerun-if-changed=data/{path}");
        let bytes = fs::read(data.join(path))?;
        let len = u32::try_from(bytes.len()).map_err(io::Error::other)?;
        bundle.extend_from_slice(&len.to_le_bytes());
        bundle.extend_from_slice(&bytes);
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&bundle)?;
    let stream = encoder.finish()?;
    let total = stream.len();
    if total > MAX_BINARY_BYTES {
        return Err(io::Error::other(format!(
            "the compressed fonts and ICC profile have {total} bytes, more than {MAX_BINARY_BYTES}"
        )));
    }
    fs::write(out.join("fonts-bundle.zlib"), stream)?;
    Ok(())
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
    let paths: Vec<String> = public.iter().cloned().chain(private).collect();
    let mut texts = Vec::new();
    for path in &paths {
        println!("cargo:rerun-if-changed=data/{path}");
        // Only large citation tables stay standalone; templates share boilerplate well.
        let standalone = PRIVATE.iter().any(|(name, _)| name == path);
        texts.push((fs::read_to_string(data.join(path))?, standalone));
    }
    println!("cargo:rerun-if-changed=data/{TERMS}");
    let (values, terms) = labels(&fs::read_to_string(data.join(TERMS))?)?;
    let mut tags = Vec::new();
    for (tag, text) in values {
        tags.push((tag.to_ascii_lowercase(), texts.len()));
        texts.push((text, false));
    }
    let (blob, groups, slots) = compress(&texts)?;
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
    writeln!(index, "/// The number of texts.").map_err(fmt)?;
    writeln!(index, "const COUNT: usize = {};", texts.len()).map_err(fmt)?;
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
    writeln!(index, "/// The group and the start and end of each text.").map_err(fmt)?;
    writeln!(
        index,
        "static SLOTS: [(usize, usize, usize); COUNT] = [\n{slots}];"
    )
    .map_err(fmt)?;
    writeln!(
        index,
        "/// The compressed start and end of each group and its uncompressed length."
    )
    .map_err(fmt)?;
    writeln!(
        index,
        "static GROUPS: &[(usize, usize, usize)] = &[\n{groups}];"
    )
    .map_err(fmt)?;
    let out = PathBuf::from(
        env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR is missing"))?,
    );
    compress_binaries(&data, &out)?;
    fs::write(out.join("data.zlib"), &blob)?;
    fs::write(out.join("data-index.rs"), index)
}
