//! Tests of the embedded PDF engine with in-memory hosts.

#![cfg(test)]

use std::collections::BTreeMap;
use std::time::Instant;

use weavon_ast::{
    Alignment, Attr, Block, Caption, Cell, ColSpec, ColWidth, Format, Inline, ListAttributes,
    ListNumberDelim, ListNumberStyle, Meta, MetaValue, Pandoc, Row, Table, TableBody, TableFoot,
    TableHead, Target, drop_deep,
};
use weavon_core::{CompatMode, Context, Error, MediaItem, PureHost, Timestamp, WriterOptions};
use weavon_pdf::{
    EmbeddedPdfOptions, PageSize, write_embedded_pdf, write_embedded_pdf_from_writer_options,
};

const HEADER: &[u8] = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n";

fn words(text: &str) -> Vec<Inline> {
    let mut out = Vec::new();
    for (index, word) in text.split(' ').enumerate() {
        if index > 0 {
            out.push(Inline::Space);
        }
        out.push(Inline::Str(word.into()));
    }
    out
}

fn para(text: &str) -> Block {
    Block::Para(words(text))
}

fn header(level: i64, id: &str, text: &str) -> Block {
    Block::header(level, Attr::new(id, vec![], vec![]), words(text))
}

fn link(url: &str, text: &str) -> Inline {
    Inline::link(Attr::default(), words(text), Target::new(url, ""))
}

fn span(class: &str, text: &str) -> Inline {
    Inline::span(Attr::new("", vec![class.into()], vec![]), words(text))
}

fn doc(meta: &[(&str, MetaValue)], blocks: Vec<Block>) -> Pandoc {
    Pandoc {
        meta: Meta(
            meta.iter()
                .map(|(key, value)| ((*key).into(), value.clone()))
                .collect(),
        ),
        blocks,
    }
}

fn meta_text(text: &str) -> MetaValue {
    MetaValue::MetaInlines(words(text))
}

fn render(doc: &Pandoc) -> Vec<u8> {
    write_embedded_pdf(doc, &EmbeddedPdfOptions::default(), &mut Context::pure()).unwrap()
}

/// Returns the file as text, with each compressed content stream in
/// decompressed form. Image streams stay as they are. Each glyph string of
/// the embedded CID fonts becomes `(text) Tj`, with the text from the
/// `/ToUnicode` CMap of its font.
fn text(pdf: &[u8]) -> String {
    decode_glyphs(&String::from_utf8_lossy(&inflate_streams(pdf)))
}

/// Returns the body of object `id` in the text form of a file.
fn object_body(file: &str, id: &str) -> Option<String> {
    let start = file.find(&format!("\n{id} 0 obj\n"))? + id.len() + 8;
    let end = file[start..].find("\nendobj\n")? + start;
    Some(file[start..end].to_owned())
}

/// Returns the `/ToUnicode` map of each font resource name.
fn unicode_maps(file: &str) -> BTreeMap<String, BTreeMap<u16, String>> {
    let mut maps = BTreeMap::new();
    let Some(start) = file.find("/Font <<") else {
        return maps;
    };
    let end = file[start + 8..]
        .find(">>")
        .map_or(file.len(), |end| start + 8 + end);
    let entries: Vec<&str> = file[start + 8..end].split_whitespace().collect();
    for entry in entries.chunks(4) {
        let [name, id, _, _] = entry else { continue };
        let Some(font) = object_body(file, id) else {
            continue;
        };
        let Some(at) = font.find("/ToUnicode ") else {
            continue;
        };
        let cmap_id = font[at + 11..].split_whitespace().next().unwrap_or("");
        let Some(cmap) = object_body(file, cmap_id) else {
            continue;
        };
        let mut map = BTreeMap::new();
        for line in cmap.lines() {
            let parts: Vec<&str> = line
                .split(['<', '>'])
                .filter(|p| !p.trim().is_empty())
                .collect();
            if let [glyph, unicode] = parts[..]
                && glyph.len() == 4
                && let Ok(glyph) = u16::from_str_radix(glyph, 16)
            {
                let units: Vec<u16> = unicode
                    .as_bytes()
                    .chunks(4)
                    .filter_map(|chunk| {
                        u16::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()
                    })
                    .collect();
                map.insert(glyph, String::from_utf16_lossy(&units));
            }
        }
        maps.insert(name.trim_start_matches('/').to_owned(), map);
    }
    maps
}

/// Replaces each glyph string (`<...> Tj` or `[<...> n <...>] TJ`) with its
/// text as `(text) Tj`.
fn decode_glyphs(file: &str) -> String {
    decode_with(&unicode_maps(file), file)
}

/// Decodes the glyph strings of `file` with the maps of `decode_glyphs`.
fn decode_with(maps: &BTreeMap<String, BTreeMap<u16, String>>, file: &str) -> String {
    if maps.is_empty() {
        return file.to_owned();
    }
    let mut out = String::with_capacity(file.len());
    let mut font: Option<&BTreeMap<u16, String>> = None;
    let mut rest = file;
    // The file offsets of the next ` Tf ` and of the next string, kept
    // until the scan passes them, so the scan stays linear.
    let mut font_at: Option<Option<usize>> = None;
    let mut string_at: Option<Option<usize>> = None;
    while !rest.is_empty() {
        let base = file.len() - rest.len();
        if font_at.is_none_or(|at| at.is_some_and(|at| at < base)) {
            font_at = Some(rest.find(" Tf ").map(|at| base + at));
        }
        if string_at.is_none_or(|at| at.is_some_and(|at| at < base)) {
            string_at = Some(rest.find(['<', '[']).map(|at| base + at));
        }
        let next_font = font_at.flatten().map(|at| at - base);
        let next_string = string_at.flatten().map(|at| at - base);
        match (next_font, next_string) {
            (Some(f), s) if s.is_none_or(|s| f < s) => {
                let head = &rest[..f];
                let name = head
                    .rsplit('/')
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .next()
                    .unwrap_or("");
                font = maps.get(name);
                out.push_str(&rest[..f + 4]);
                rest = &rest[f + 4..];
            }
            (_, Some(s)) => {
                out.push_str(&rest[..s]);
                rest = &rest[s..];
                // The engine writes each text object on one line.
                let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
                let (end, op) = if rest.starts_with("[<") {
                    (line.find("] TJ").map(|e| e + 4), "TJ")
                } else if rest[1..].starts_with(|c: char| c.is_ascii_hexdigit()) {
                    (line.find("> Tj").map(|e| e + 4), "Tj")
                } else {
                    (None, "")
                };
                let Some(map) = font else {
                    out.push_str(&rest[..1]);
                    rest = &rest[1..];
                    continue;
                };
                let Some(end) = end.filter(|e| {
                    let inner = &rest[1..e - 4];
                    !inner.contains('<') || op == "TJ"
                }) else {
                    out.push_str(&rest[..1]);
                    rest = &rest[1..];
                    continue;
                };
                let inner = &rest[..end - 4];
                if !inner[1..]
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() || " <>-0123456789".contains(c))
                {
                    out.push_str(&rest[..1]);
                    rest = &rest[1..];
                    continue;
                }
                let mut decoded = String::new();
                for part in inner.split('<').skip(1) {
                    let hex = part.split('>').next().unwrap_or("");
                    for chunk in hex.as_bytes().chunks(4) {
                        let glyph =
                            u16::from_str_radix(std::str::from_utf8(chunk).unwrap_or("0"), 16)
                                .unwrap_or(0);
                        decoded.push_str(map.get(&glyph).map_or("\u{FFFD}", String::as_str));
                    }
                }
                out.push('(');
                for c in decoded.chars() {
                    if matches!(c, '(' | ')' | '\\') {
                        out.push('\\');
                    }
                    out.push(c);
                }
                out.push_str(") Tj");
                rest = &rest[end..];
            }
            _ => {
                out.push_str(rest);
                rest = "";
            }
        }
    }
    out
}

/// One stream of the file: the dictionary text and the data range.
struct RawStream {
    dict: String,
    data: std::ops::Range<usize>,
}

/// Returns each stream of the file, with the data range from `/Length`.
fn raw_streams(pdf: &[u8]) -> Vec<RawStream> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(start) = find(pdf, b">>\nstream\n", from) {
        let dict_start = rfind(&pdf[..start], b"<< /Length ").unwrap();
        let dict = String::from_utf8_lossy(&pdf[dict_start..start + 2]).into_owned();
        let length: usize = dict[11..]
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let data_start = start + 10;
        let data = data_start..data_start + length;
        assert!(pdf[data.end..].starts_with(b"\nendstream"), "stream length");
        from = data.end;
        out.push(RawStream { dict, data });
    }
    out
}

/// Returns a copy of the file with each compressed non-image stream in
/// decompressed form. The copy has wrong offsets and lengths, so it is only
/// for text checks.
fn inflate_streams(pdf: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pdf.len() * 4);
    let mut copied = 0;
    for stream in raw_streams(pdf) {
        if !stream.dict.contains("/FlateDecode") || stream.dict.contains("/Subtype /Image") {
            continue;
        }
        out.extend_from_slice(&pdf[copied..stream.data.start]);
        out.extend(inflate(&pdf[stream.data.clone()]));
        copied = stream.data.end;
    }
    out.extend_from_slice(&pdf[copied..]);
    out
}

fn inflate(data: &[u8]) -> Vec<u8> {
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data)
        .read_to_end(&mut out)
        .expect("valid zlib data");
    out
}

fn utf16_hex(text: &str) -> String {
    let mut out = String::from("<FEFF");
    for unit in text.encode_utf16() {
        out.push_str(&format!("{unit:04X}"));
    }
    out.push('>');
    out
}

fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|index| index + from)
}

fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .rposition(|window| window == needle)
}

/// Checks the header, each cross-reference offset, each stream length, the
/// trailer and the end marker. Returns the number of objects.
fn check_structure(pdf: &[u8]) -> usize {
    assert!(pdf.starts_with(HEADER), "binary header");
    assert!(pdf.ends_with(b"%%EOF\n"), "end marker");
    let marker = rfind(pdf, b"startxref\n").expect("startxref");
    let tail = text(&pdf[marker + 10..]);
    let xref_offset: usize = tail.lines().next().unwrap().parse().unwrap();
    assert!(pdf[xref_offset..].starts_with(b"xref\n0 "), "xref position");
    let table = &pdf[xref_offset + 7..];
    let line_end = table.iter().position(|&byte| byte == b'\n').unwrap();
    let size: usize = text(&table[..line_end]).parse().unwrap();
    let entries = &table[line_end + 1..];
    assert_eq!(&entries[..20], b"0000000000 65535 f \n");
    for number in 1..size {
        let entry = &entries[number * 20..number * 20 + 20];
        assert_eq!(&entry[10..], b" 00000 n \n", "entry {number}");
        let offset: usize = text(&entry[..10]).parse().unwrap();
        let expected = format!("{number} 0 obj\n");
        assert!(
            pdf[offset..].starts_with(expected.as_bytes()),
            "object {number} at offset {offset}"
        );
    }
    let trailer = text(&entries[size * 20..]);
    assert!(trailer.starts_with("trailer\n<< "), "trailer");
    assert!(trailer.contains(&format!("/Size {size} ")));
    assert!(trailer.contains("/Root 1 0 R") && trailer.contains("/Info 3 0 R"));
    assert!(trailer.contains("/ID [<"));

    let streams = raw_streams(pdf);
    assert_eq!(
        streams.len(),
        String::from_utf8_lossy(pdf)
            .matches("\nendstream\n")
            .count()
    );
    for stream in &streams {
        if stream.dict.contains("/FlateDecode") {
            inflate(&pdf[stream.data.clone()]);
        }
    }
    size
}

fn page_count(pdf: &[u8]) -> usize {
    text(pdf).matches("/Type /Page ").count()
}

fn rich_document() -> Pandoc {
    let callout = Block::div(
        Attr::new(
            "",
            vec!["callout".into()],
            vec![("kind".into(), "warning".into())],
        ),
        vec![para("Back up your data first.")],
    );
    let cell = |text: &str| Cell {
        attr: Attr::default(),
        align: Alignment::AlignDefault,
        row_span: 1,
        col_span: 1,
        content: vec![Block::Plain(words(text))],
    };
    let row = |cells: [&str; 3]| Row {
        attr: Attr::default(),
        cells: cells.iter().map(|text| cell(text)).collect(),
    };
    let table = Table {
        attr: Attr::default(),
        caption: Caption {
            short: None,
            long: vec![para("Engine comparison")],
        },
        col_specs: vec![
            ColSpec {
                align: Alignment::AlignLeft,
                width: ColWidth::ColWidthDefault,
            };
            3
        ],
        head: TableHead {
            attr: Attr::default(),
            rows: vec![row(["Engine", "Speed", "Needs TeX"])],
        },
        bodies: vec![TableBody {
            attr: Attr::default(),
            row_head_columns: 0,
            head: vec![],
            body: vec![
                row(["embedded", "fast", "no"]),
                row(["pdflatex", "slow", "yes"]),
            ],
        }],
        foot: TableFoot {
            attr: Attr::default(),
            rows: vec![],
        },
    };
    let mut rich = words("Mixed");
    rich.extend([
        Inline::Space,
        Inline::Strong(words("bold")),
        Inline::Space,
        Inline::Emph(words("italic")),
        Inline::Space,
        Inline::code(Attr::default(), "let x = 1;".into()),
        Inline::Space,
        Inline::Strikeout(words("gone")),
        Inline::Space,
        link("https://example.org/a b", "external"),
        Inline::Space,
        link("#sec", "internal"),
        Inline::Space,
        link("javascript:alert(1)", "unsafe"),
        Inline::Note(vec![para("A footnote.")]),
    ]);
    doc(
        &[
            ("title", meta_text("Rich Report \u{2013} \u{dc}nic\u{f6}de")),
            (
                "author",
                MetaValue::MetaList(vec![meta_text("Ada Lovelace"), meta_text("Grace Hopper")]),
            ),
            ("lang", MetaValue::MetaString("de-DE".into())),
        ],
        vec![
            header(1, "intro", "Introduction"),
            Block::Para(rich),
            header(2, "sec", "Details"),
            Block::BulletList(vec![
                vec![Block::Plain(words("first"))],
                vec![
                    Block::Plain(words("second")),
                    Block::ordered_list(
                        ListAttributes {
                            start: 3,
                            style: ListNumberStyle::LowerRoman,
                            delim: ListNumberDelim::OneParen,
                        },
                        vec![vec![Block::Plain(words("nested"))]],
                    ),
                ],
            ]),
            header(3, "deep", "Deep dive"),
            Block::code_block(
                Attr::default(),
                "fn main() {\n\tprintln!(\"hi\");\n}".into(),
            ),
            Block::Table(Box::new(table)),
            callout,
            Block::Para(vec![
                span("insertion", "added text"),
                Inline::Space,
                span("deletion", "removed text"),
            ]),
            Block::HorizontalRule,
            Block::BlockQuote(vec![para("Quoted words.")]),
        ],
    )
}

#[test]
fn writes_a_valid_pdf_file_structure() {
    let pdf = render(&doc(&[], vec![para("Hello, world.")]));
    let objects = check_structure(&pdf);
    assert!(objects > 10);
    assert_eq!(page_count(&pdf), 1);
    let body = text(&pdf);
    assert!(body.contains("(Hello, world.) Tj"));
    // One embedded TrueType subset as a CID font with a Unicode map; no
    // standard Type 1 font and no WinAnsi encoding.
    for entry in [
        "/Subtype /Type0",
        "/Encoding /Identity-H",
        "/Subtype /CIDFontType2",
        "/CIDToGIDMap /Identity",
        "/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>",
        "+Arimo",
        " /W [",
        "/FontFile2 ",
        "/ToUnicode ",
        " /Length1 ",
    ] {
        assert!(body.contains(entry), "{entry}");
    }
    assert_eq!(body.matches("/FontFile2 ").count(), 1, "only the used face");
    assert!(!body.contains("/Type1") && !body.contains("WinAnsi"));
    // PDF/A-2u with PDF/UA-1 by default.
    assert!(body.contains(
        "/OutputIntents [<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB)"
    ));
    assert!(body.contains("<pdfaid:part>2</pdfaid:part>"));
    assert!(body.contains("<pdfaid:conformance>U</pdfaid:conformance>"));
    assert!(body.contains("<pdfuaid:part>1</pdfuaid:part>"));
    assert!(body.contains("/MediaBox [0 0 612 792]"));
    assert!(body.contains("/Lang (en)"));
    assert!(body.contains("/ViewerPreferences << /DisplayDocTitle true >>"));
    assert!(body.contains("/Creator (Weavon) /Producer (Weavon Embedded PDF Engine)"));
}

#[test]
fn an_untitled_pdf_ua_document_gets_a_title() {
    let info_title = |body: &str| -> Option<String> {
        let end = body.find(" /Creator (Weavon)")?;
        let start = body[..end].rfind("\n<< /Title ")? + "\n<< /Title ".len();
        let title = &body[start..end];
        (!title.contains("endobj")).then(|| title.to_owned())
    };
    let dc_title = |body: &str| -> Option<String> {
        let start = body.find("<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">")? + 48;
        let end = start + body[start..].find("</rdf:li>")?;
        Some(body[start..end].to_owned())
    };
    let cases = [
        (
            vec![para("Body first."), header(2, "a", "First heading")],
            "First heading",
        ),
        (vec![para("No heading at all.")], "Untitled"),
    ];
    for (blocks, expected) in cases {
        let pdf = render(&doc(&[], blocks));
        check_structure(&pdf);
        let body = text(&pdf);
        assert_eq!(info_title(&body), Some(utf16_hex(expected)), "{expected}");
        assert_eq!(dc_title(&body).as_deref(), Some(expected));
        assert!(body.contains("<pdfuaid:part>1</pdfuaid:part>"));
    }
    // Without PDF/UA-1 the engine does not invent a title.
    let options = EmbeddedPdfOptions {
        standards: Some(vec![PdfStandard::A2b]),
        ..EmbeddedPdfOptions::default()
    };
    let pdf =
        write_embedded_pdf(&doc(&[], vec![para("x")]), &options, &mut Context::pure()).unwrap();
    let body = text(&pdf);
    assert_eq!(info_title(&body), None);
    assert!(!body.contains("<dc:title>"));
}

#[test]
fn a_shared_glyph_keeps_both_characters_for_extraction() {
    let pdf = render(&doc(&[], vec![para("1\u{2044}2 and 3\u{2215}4")]));
    check_structure(&pdf);
    let raw = String::from_utf8_lossy(&inflate_streams(&pdf)).into_owned();
    assert_eq!(
        raw.matches("/Span << /ActualText <FEFF2215> >> BDC ")
            .count(),
        1
    );
    assert_eq!(raw.matches("BDC").count(), raw.matches("EMC").count());
    // `/ToUnicode` keeps the first character of the glyph.
    assert!(text(&pdf).contains("\u{2044}"));
}

#[test]
fn renders_a_rich_document_with_links_outlines_and_metadata() {
    let mut context = Context::pure();
    let pdf = write_embedded_pdf(
        &rich_document(),
        &EmbeddedPdfOptions::default(),
        &mut context,
    )
    .unwrap();
    check_structure(&pdf);
    let body = text(&pdf);

    // Metadata in UTF-16BE, and the language.
    assert!(body.contains(&format!(
        "/Title {}",
        utf16_hex("Rich Report \u{2013} \u{dc}nic\u{f6}de")
    )));
    assert!(body.contains(&format!(
        "/Author {}",
        utf16_hex("Ada Lovelace, Grace Hopper")
    )));
    assert!(body.contains("/Lang (de-DE)"));

    // The outline has the three headings with the H3 under the H2.
    assert!(body.contains("/PageMode /UseOutlines"));
    for title in ["Introduction", "Details", "Deep dive"] {
        assert!(
            body.contains(&format!("/Title {}", utf16_hex(title))),
            "{title}"
        );
    }
    assert!(body.contains("/Type /Outlines"));
    assert!(body.contains("/Count 1 /Dest"), "the H2 has one child");

    // Links: one URI, the internal anchor and the footnote; no script.
    assert!(body.contains("/Subtype /Link"));
    assert!(body.contains("/A << /S /URI /URI (https://example.org/a%20b) >>"));
    let internal = body.matches("/Border [0 0 0] /Dest [").count();
    assert_eq!(internal, 2, "the #sec link and the footnote link");
    assert_eq!(body.matches("/S /URI").count(), 1);
    assert!(!body.to_ascii_lowercase().contains("javascript"));

    // Text and styles.
    for snippet in [
        "(Introduction) Tj",
        "(bold) Tj",
        "(let x = 1;) Tj",
        "(fn main\\(\\) {) Tj",
        "(    println!\\(\"hi\"\\);) Tj",
        "(Needs TeX) Tj",
        "(Warning) Tj",
        "(Back up your data first.) Tj",
        "(Notes) Tj",
        "(A footnote.) Tj",
        "(iii\\)) Tj",
        "(\u{2022}) Tj",
        "(Engine comparison) Tj",
    ] {
        assert!(body.contains(snippet), "{snippet}");
    }
    for color in [
        "0.08 0.34 0.68 rg", // link
        "0 0.47 0.2 rg",     // insertion
        "0.74 0.07 0.2 rg",  // deletion
        "0.95 0.96 0.97 rg", // code block fill
        "0.92 0.94 0.97 rg", // table header fill
        "0.86 0.58 0.08 rg", // warning callout accent
        "0.75 0.78 0.82 rg", // block quote bar
    ] {
        assert!(body.contains(color), "{color}");
    }
    assert!(body.contains("/F2 22 Tf"), "H1 size");
    assert!(body.contains("/F2 17 Tf"), "H2 size");
    assert!(body.contains("/F2 14 Tf"), "H3 size");
    assert!(body.contains("/F5 "), "code font");
    assert!(context.diagnostics().is_empty());
}

#[test]
fn writes_only_ascii_after_the_binary_header() {
    let pdf = render(&doc(
        &[("title", meta_text("\u{4E2D}\u{6587} title"))],
        vec![para(
            "na\u{ef}ve \u{2014} \u{201C}quoted\u{201D} \u{2192} \u{2264} \u{4E2D} \u{1F600} caf\u{e9}",
        )],
    ));
    check_structure(&pdf);
    // The file syntax and the content streams are ASCII. Only the XMP
    // metadata has UTF-8 text.
    let streams = raw_streams(&pdf);
    let mut outside = Vec::new();
    let mut copied = HEADER.len();
    for stream in &streams {
        outside.extend_from_slice(&pdf[copied..stream.data.start]);
        copied = stream.data.end;
        if stream.dict.contains("/Subtype /XML") {
            assert!(String::from_utf8(pdf[stream.data.clone()].to_vec()).is_ok());
        } else if stream.dict.contains(" /Length1 ") || stream.dict.contains(" /N 3") {
            // A font program or the ICC profile is binary data.
        } else {
            assert!(inflate(&pdf[stream.data.clone()]).iter().all(u8::is_ascii));
        }
    }
    outside.extend_from_slice(&pdf[copied..]);
    assert!(outside.iter().all(u8::is_ascii));
    let body = text(&pdf);
    // The core fonts have the Latin, punctuation and arrow glyphs; a glyph
    // that no font has becomes `?`.
    assert!(body.contains(
        "(na\u{ef}ve \u{2014} \u{201C}quoted\u{201D} \u{2192} \u{2264} ? ? caf\u{e9}) Tj"
    ));
    assert!(body.contains(&utf16_hex("\u{4E2D}\u{6587} title")));
}

#[test]
fn paginates_long_documents_with_page_numbers() {
    let sentence =
        "The quick brown fox jumps over the lazy dog and keeps running across the field.";
    let mut blocks = Vec::new();
    for section in 0..12 {
        blocks.push(header(1, &format!("s{section}"), "Section"));
        for _ in 0..12 {
            blocks.push(para(&format!("{sentence} {sentence} {sentence}")));
        }
    }
    let pdf = render(&doc(&[], blocks));
    check_structure(&pdf);
    let pages = page_count(&pdf);
    assert!(pages >= 5, "{pages} pages");
    let body = text(&pdf);
    assert!(body.contains(&format!("/Count {pages} >>")));
    for number in 1..=pages {
        assert!(
            body.contains(&format!("({number}) Tj ET")),
            "page number {number}"
        );
    }

    // No heading sits alone at the bottom of a page: each page that
    // contains a heading has body text after it.
    for content in body.split("stream\n").skip(1) {
        if let Some(position) = content.find("(Section) Tj") {
            assert!(content[position..].contains("(The quick"));
        }
    }

    let options = EmbeddedPdfOptions {
        page_numbers: false,
        ..EmbeddedPdfOptions::default()
    };
    let pdf =
        write_embedded_pdf(&doc(&[], vec![para("x")]), &options, &mut Context::pure()).unwrap();
    assert!(!text(&pdf).contains("(1) Tj"));
}

#[test]
fn source_date_epoch_gives_identical_bytes_on_different_clocks() {
    let run = |clock: i64, epoch: Option<i64>| {
        let host = PureHost {
            time: Timestamp {
                unix_seconds: clock,
                nanoseconds: 123,
                utc_offset_minutes: 0,
            },
            ..PureHost::default()
        };
        let mut context = Context::new(Box::new(host));
        if epoch.is_some() {
            context.set_source_date_epoch(epoch);
        }
        write_embedded_pdf(
            &rich_document(),
            &EmbeddedPdfOptions::default(),
            &mut context,
        )
        .unwrap()
    };
    let first = run(1, Some(1_700_000_000));
    let second = run(2_000_000_000, Some(1_700_000_000));
    assert_eq!(first, second);
    let body = text(&first);
    assert!(body.contains("/CreationDate (D:20231114221320Z) /ModDate (D:20231114221320Z)"));
    assert_ne!(
        first,
        run(1_700_000_000, Some(1_700_000_001)),
        "the epoch changes the bytes"
    );

    // With no epoch, the host clock gives the dates.
    let clocked = text(&run(0, None));
    assert!(clocked.contains("/CreationDate (D:19700101000000Z)"));

    // In native mode the host variable gives the epoch.
    let host = PureHost {
        environment: BTreeMap::from([("SOURCE_DATE_EPOCH".into(), "86400".into())]),
        ..PureHost::default()
    };
    let mut context = Context::new(Box::new(host)).with_compat(CompatMode::Native);
    let pdf = write_embedded_pdf(
        &rich_document(),
        &EmbeddedPdfOptions::default(),
        &mut context,
    )
    .unwrap();
    assert!(text(&pdf).contains("/CreationDate (D:19700102000000Z)"));
}

#[test]
fn warns_about_unsupported_raw_latex() {
    let mut context = Context::pure();
    let document = doc(
        &[],
        vec![
            para("Before."),
            Block::raw_block(
                Format::new("latex"),
                "\\usepackage{tikz}\n\\begin{tikzpicture}\\draw (0,0) -- (1,1);\\end{tikzpicture}"
                    .into(),
            ),
            Block::raw_block(Format::new("tex"), "\\newpage".into()),
            Block::raw_block(Format::new("html"), "<b>skipped</b>".into()),
            para("After."),
        ],
    );
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    // The package, the environment and the raw HTML each give a warning.
    let diagnostics = context.diagnostics();
    let codes: Vec<&str> = diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(
        codes,
        [
            "W_PDF_LATEX_PACKAGE_UNSUPPORTED",
            "W_PDF_UNSUPPORTED_RAW_LATEX",
            "W_PDF_RAW_HTML_IGNORED"
        ]
    );
    assert!(diagnostics[0].message.contains("tikz"));
    assert!(diagnostics[1].message.contains("\\begin{tikzpicture}"));
    assert!(
        diagnostics[1]
            .help
            .as_deref()
            .is_some_and(|help| help.contains("--pdf-fallback=fragment"))
    );
    assert!(diagnostics[2].message.contains("<b>"));
    assert_eq!(page_count(&pdf), 2, "\\newpage starts a new page");
    assert!(!text(&pdf).contains("skipped"));
}

#[test]
fn stops_at_the_page_limit() {
    let blocks = (0..400).map(|_| para("A line of text.")).collect();
    let options = EmbeddedPdfOptions {
        max_pages: 2,
        ..EmbeddedPdfOptions::default()
    };
    let error = write_embedded_pdf(&doc(&[], blocks), &options, &mut Context::pure()).unwrap_err();
    assert!(
        matches!(&error, Error::Pdf(message) if message.contains("more than 2 pages")),
        "{error:?}"
    );
}

#[test]
fn stops_at_the_output_size_limit() {
    let blocks = (0..30)
        .map(|_| para("Some words for the size limit."))
        .collect();
    let mut context = Context::pure();
    context.limits.max_output_size = 3000;
    let error = write_embedded_pdf(
        &doc(&[], blocks),
        &EmbeddedPdfOptions::default(),
        &mut context,
    )
    .unwrap_err();
    assert_eq!(
        error,
        Error::Pdf("The PDF output exceeds 3000 bytes.".into())
    );

    // A large document stops during layout, before the whole file exists.
    let blocks = (0..5000)
        .map(|_| para("Some words for the size limit."))
        .collect();
    let mut context = Context::pure();
    context.limits.max_output_size = 20_000;
    let error = write_embedded_pdf(
        &doc(&[], blocks),
        &EmbeddedPdfOptions::default(),
        &mut context,
    )
    .unwrap_err();
    assert_eq!(
        error,
        Error::Pdf("The PDF output exceeds 20000 bytes.".into())
    );
}

#[test]
fn stops_at_the_deadline() {
    let mut context = Context::pure();
    context.set_deadline(Some(Instant::now()));
    let error = write_embedded_pdf(
        &rich_document(),
        &EmbeddedPdfOptions::default(),
        &mut context,
    )
    .unwrap_err();
    assert_eq!(error, Error::App("The conversion deadline passed.".into()));
}

#[test]
fn removes_unsafe_links() {
    let document = doc(
        &[],
        vec![Block::Para(vec![
            link("javascript:alert(1)", "a"),
            Inline::Space,
            link(" JavaScript:alert(2)", "b"),
            Inline::Space,
            link("java\tscript:alert(3)", "c"),
            Inline::Space,
            link("data:text/html,x", "d"),
            Inline::Space,
            link("#missing", "e"),
            Inline::Space,
            link("mailto:someone@example.org", "f"),
        ])],
    );
    let body = text(&render(&document));
    // The XMP packet has `rdf:Description`, so the check looks for the
    // scheme and the word `javascript`.
    let lower = body.to_ascii_lowercase();
    assert!(!lower.contains("script:") && !lower.contains("javascript"));
    assert!(!body.contains("data:"));
    assert_eq!(body.matches("/Subtype /Link").count(), 1);
    assert!(body.contains("/URI (mailto:someone@example.org)"));
    // The text of each removed link stays as plain text in one run. A link
    // to a missing anchor keeps the link color but gets no link area.
    assert!(body.contains("(a b c d ) Tj"));
}

#[test]
fn runs_in_process_on_a_sandboxed_host() {
    let mut context = Context::new(Box::new(PureHost::sandboxed()));
    assert!(context.host().is_sandboxed());
    let pdf = write_embedded_pdf(
        &rich_document(),
        &EmbeddedPdfOptions::default(),
        &mut context,
    )
    .unwrap();
    check_structure(&pdf);
}

#[test]
fn survives_deeply_nested_documents() {
    let mut block = para("core");
    for _ in 0..20_000 {
        block = Block::BlockQuote(vec![block]);
    }
    let mut inline = Inline::Str("deep".into());
    for _ in 0..20_000 {
        inline = Inline::Emph(vec![inline]);
    }
    let document = doc(&[], vec![block, Block::Para(vec![inline])]);
    let pdf = render(&document);
    check_structure(&pdf);
    let body = text(&pdf);
    assert!(body.contains("(core) Tj") && body.contains("(deep) Tj"));
    drop_deep(document);
}

#[test]
fn splits_overlong_words_and_code_lines() {
    let long = "x".repeat(2000);
    let document = doc(
        &[],
        vec![
            para(&long),
            Block::code_block(Attr::default(), "y".repeat(2000).into()),
        ],
    );
    let pdf = render(&document);
    check_structure(&pdf);
    // Each line fits in the 468 pt content width.
    let body = text(&pdf);
    let x_width = 500.0 * 11.0 / 1000.0;
    let per_line = (468.0 / x_width) as usize;
    assert!(body.contains(&format!("({}) Tj", "x".repeat(per_line))));
    assert!(!body.contains(&format!("({}", "x".repeat(per_line + 1))));
}

#[test]
fn repeats_table_headers_across_pages() {
    let cell = |text: &str| Cell {
        attr: Attr::default(),
        align: Alignment::AlignDefault,
        row_span: 1,
        col_span: 1,
        content: vec![Block::Plain(words(text))],
    };
    let row = |left: &str, right: &str| Row {
        attr: Attr::default(),
        cells: vec![cell(left), cell(right)],
    };
    let table = Table {
        attr: Attr::default(),
        caption: Caption::default(),
        col_specs: vec![
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidthDefault,
            };
            2
        ],
        head: TableHead {
            attr: Attr::default(),
            rows: vec![row("Key", "Value")],
        },
        bodies: vec![TableBody {
            attr: Attr::default(),
            row_head_columns: 0,
            head: vec![],
            body: (0..120)
                .map(|index| row(&format!("k{index}"), "v"))
                .collect(),
        }],
        foot: TableFoot::default(),
    };
    let pdf = render(&doc(&[], vec![Block::Table(Box::new(table))]));
    check_structure(&pdf);
    let pages = page_count(&pdf);
    assert!(pages >= 3);
    assert_eq!(text(&pdf).matches("(Key) Tj").count(), pages);
}

#[test]
fn reads_settings_from_writer_options_and_metadata() {
    let document = doc(
        &[
            ("title", meta_text("Meta title")),
            (
                "geometry",
                MetaValue::MetaList(vec![MetaValue::MetaString("margin=2cm".into())]),
            ),
        ],
        vec![para("Body.")],
    );
    let mut options = WriterOptions::default();
    options.variables.insert("papersize", "a4");
    options.variables.insert("title", "Variable title");
    options.variables.insert("fontsize", "12pt");
    options.variables.insert("pagestyle", "empty");
    let pdf =
        write_embedded_pdf_from_writer_options(&document, &options, &mut Context::pure()).unwrap();
    check_structure(&pdf);
    let body = text(&pdf);
    assert!(body.contains("/MediaBox [0 0 595.28 841.89]"));
    assert!(body.contains(&format!("/Title {}", utf16_hex("Variable title"))));
    assert!(body.contains("(Variable title) Tj"));
    assert!(body.contains("/F1 12 Tf"));
    assert!(!body.contains("(1) Tj"));
    // A 2 cm margin puts the body text at x = 56.69.
    assert!(body.contains("56.69 "));
}

#[test]
fn rejects_invalid_options() {
    let document = doc(&[], vec![para("x")]);
    for options in [
        EmbeddedPdfOptions {
            margin_pt: 300.0,
            ..EmbeddedPdfOptions::default()
        },
        EmbeddedPdfOptions {
            font_size_pt: f64::NAN,
            ..EmbeddedPdfOptions::default()
        },
        EmbeddedPdfOptions {
            page_size: PageSize::Custom {
                width_pt: 10.0,
                height_pt: 10.0,
            },
            ..EmbeddedPdfOptions::default()
        },
        EmbeddedPdfOptions {
            max_pages: 0,
            ..EmbeddedPdfOptions::default()
        },
    ] {
        let error = write_embedded_pdf(&document, &options, &mut Context::pure()).unwrap_err();
        assert!(matches!(error, Error::Pdf(_)), "{options:?}");
    }
}

/// Returns each content stream of the file.
/// Returns the page content streams, with the glyph strings decoded as
/// `text` does. The `/ToUnicode` CMaps are not content streams.
fn content_streams(pdf: &[u8]) -> Vec<String> {
    let maps = unicode_maps(&String::from_utf8_lossy(&inflate_streams(pdf)));
    raw_streams(pdf)
        .into_iter()
        .filter(|stream| {
            stream.dict.ends_with(" /Filter /FlateDecode >>") && !stream.dict.contains("/Subtype")
        })
        .map(|stream| String::from_utf8(inflate(&pdf[stream.data])).unwrap())
        .filter(|content| !content.contains("begincmap"))
        .map(|content| decode_with(&maps, &content))
        .collect()
}

/// Returns the vertical position of each text object.
fn text_positions(pdf: &[u8]) -> Vec<f64> {
    let body = text(pdf);
    body.split(" Td ")
        .filter_map(|part| part.split_whitespace().last()?.parse().ok())
        .collect()
}

/// Writes `number` as a name of lowercase letters, for example `baa`.
fn letter_name(mut number: usize) -> String {
    let mut name = String::from("x");
    loop {
        name.push(char::from(b'a' + (number % 26) as u8));
        number /= 26;
        if number == 0 {
            return name;
        }
    }
}

#[test]
fn scans_large_raw_latex_in_linear_time() {
    let mut raw = String::new();
    let mut count = 0;
    while raw.len() < 200_000 {
        raw.push('\\');
        raw.push_str(&letter_name(count));
        raw.push(' ');
        count += 1;
    }
    assert!(count > 20_000, "{count} distinct commands");
    let document = doc(
        &[],
        vec![Block::raw_block(Format::new("latex"), raw.into())],
    );
    let mut context = Context::pure();
    let started = Instant::now();
    write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    let elapsed = started.elapsed();
    assert!(elapsed.as_secs_f64() < 3.0, "{elapsed:?}");
    let diagnostics = context.diagnostics();
    assert_eq!(diagnostics.len(), 1);
    let message = &diagnostics[0].message;
    assert_eq!(message.matches('\\').count(), 5, "{message}");
    assert!(message.ends_with(", ...."), "{message}");
}

#[test]
fn writes_many_flat_outline_items_in_linear_time() {
    let blocks = (0..10_000)
        .map(|index| header(6, &format!("h{index}"), "a"))
        .collect();
    let options = EmbeddedPdfOptions {
        page_size: PageSize::Custom {
            width_pt: 14_400.0,
            height_pt: 14_400.0,
        },
        font_size_pt: 4.0,
        ..EmbeddedPdfOptions::default()
    };
    let started = Instant::now();
    let pdf = write_embedded_pdf(&doc(&[], blocks), &options, &mut Context::pure()).unwrap();
    let elapsed = started.elapsed();
    assert!(elapsed.as_secs_f64() < 5.0, "{elapsed:?}");
    check_structure(&pdf);
    let body = text(&pdf);
    assert_eq!(body.matches(" /Prev ").count(), 9_999);
    assert_eq!(body.matches(" /Next ").count(), 9_999);
    assert!(body.contains("/Count 10000 >>"));
}

#[test]
fn frames_do_not_add_blank_pages() {
    let options = EmbeddedPdfOptions {
        page_size: PageSize::Custom {
            width_pt: 400.0,
            height_pt: 216.0,
        },
        font_size_pt: 30.0,
        page_numbers: false,
        ..EmbeddedPdfOptions::default()
    };
    // Two lines need more room than the page has, so each paragraph checks
    // for space and breaks the page.
    let paragraphs: Vec<Block> = ["One", "Two", "Three"]
        .map(|word| {
            Block::Para(vec![
                Inline::Str(word.into()),
                Inline::LineBreak,
                Inline::Str(word.into()),
            ])
        })
        .into();
    let plain = write_embedded_pdf(
        &doc(&[], paragraphs.clone()),
        &options,
        &mut Context::pure(),
    )
    .unwrap();
    let quoted = write_embedded_pdf(
        &doc(&[], vec![Block::BlockQuote(paragraphs)]),
        &options,
        &mut Context::pure(),
    )
    .unwrap();
    check_structure(&quoted);
    assert_eq!(page_count(&quoted), page_count(&plain));
    for stream in content_streams(&quoted) {
        assert!(stream.contains(" Tj"), "blank page: {stream:?}");
    }
}

#[test]
fn table_rows_stay_above_the_bottom_margin() {
    let cell = |content: Vec<Inline>| Cell {
        attr: Attr::default(),
        align: Alignment::AlignDefault,
        row_span: 1,
        col_span: 1,
        content: vec![Block::Plain(content)],
    };
    // A header of 47 lines leaves no room for a body line on a page.
    let mut tall = Vec::new();
    for index in 0..47 {
        if index > 0 {
            tall.push(Inline::LineBreak);
        }
        tall.push(Inline::Str(format!("h{index}").into()));
    }
    let table = Table {
        attr: Attr::default(),
        caption: Caption::default(),
        col_specs: vec![ColSpec {
            align: Alignment::AlignDefault,
            width: ColWidth::ColWidthDefault,
        }],
        head: TableHead {
            attr: Attr::default(),
            rows: vec![Row {
                attr: Attr::default(),
                cells: vec![cell(tall)],
            }],
        },
        bodies: vec![TableBody {
            attr: Attr::default(),
            row_head_columns: 0,
            head: vec![],
            body: (0..100)
                .map(|index| Row {
                    attr: Attr::default(),
                    cells: vec![cell(words(&format!("r{index}")))],
                })
                .collect(),
        }],
        foot: TableFoot::default(),
    };
    let options = EmbeddedPdfOptions {
        page_numbers: false,
        ..EmbeddedPdfOptions::default()
    };
    let pdf = write_embedded_pdf(
        &doc(&[], vec![Block::Table(Box::new(table))]),
        &options,
        &mut Context::pure(),
    )
    .unwrap();
    check_structure(&pdf);
    let body = text(&pdf);
    assert_eq!(body.matches("(h0) Tj").count(), 1, "the header draws once");
    for index in 0..100 {
        assert_eq!(body.matches(&format!("(r{index}) Tj")).count(), 1);
    }
    for y in text_positions(&pdf) {
        assert!(y > 72.0, "text at y = {y} is below the bottom margin");
    }
}

// Images, compression and the tagged structure.

const RGB_JPEG: &[u8] = include_bytes!("fixtures/rgb.jpg");

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = kind.to_vec();
    crc_input.extend_from_slice(data);
    out.extend(crc32(&crc_input).to_be_bytes());
    out
}

fn zlib(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

/// Applies PNG filter `filter` to unfiltered rows and returns the
/// scanlines with their filter bytes.
fn filter_rows(rows: &[Vec<u8>], step: usize, filter: u8) -> Vec<u8> {
    let mut out = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let zero = vec![0u8; row.len()];
        let above = if index == 0 { &zero } else { &rows[index - 1] };
        out.push(filter);
        for i in 0..row.len() {
            let left = if i >= step { row[i - step] } else { 0 };
            let corner = if i >= step { above[i - step] } else { 0 };
            let predictor = match filter {
                0 => 0,
                1 => left,
                2 => above[i],
                3 => ((u16::from(left) + u16::from(above[i])) / 2) as u8,
                _ => {
                    let p = i16::from(left) + i16::from(above[i]) - i16::from(corner);
                    let (pa, pb, pc) = (
                        (p - i16::from(left)).abs(),
                        (p - i16::from(above[i])).abs(),
                        (p - i16::from(corner)).abs(),
                    );
                    if pa <= pb && pa <= pc {
                        left
                    } else if pb <= pc {
                        above[i]
                    } else {
                        corner
                    }
                }
            };
            out.push(row[i].wrapping_sub(predictor));
        }
    }
    out
}

/// Builds a PNG file from scanlines that already have filter bytes.
fn png(
    width: u32,
    height: u32,
    depth: u8,
    color_type: u8,
    scanlines: &[u8],
    extra: &[(&[u8; 4], &[u8])],
) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = width.to_be_bytes().to_vec();
    header.extend(height.to_be_bytes());
    header.extend([depth, color_type, 0, 0, 0]);
    out.extend(png_chunk(b"IHDR", &header));
    for (kind, data) in extra {
        out.extend(png_chunk(kind, data));
    }
    out.extend(png_chunk(b"IDAT", &zlib(scanlines)));
    out.extend(png_chunk(b"IEND", b""));
    out
}

/// Builds an 8-bit PNG file from unfiltered rows, with filter `filter`.
fn png_rows(width: u32, color_type: u8, rows: &[Vec<u8>], filter: u8) -> Vec<u8> {
    let channels = match color_type {
        2 => 3,
        4 => 2,
        6 => 4,
        _ => 1,
    };
    png(
        width,
        rows.len() as u32,
        8,
        color_type,
        &filter_rows(rows, channels, filter),
        &[],
    )
}

/// Builds the marker segments of a JPEG file without image data that the
/// engine decodes: SOI, an optional Adobe segment, the frame header, a scan
/// header and EOI.
fn jpeg(precision: u8, width: u16, height: u16, components: u8, adobe: bool) -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    out.extend([0xFF, 0xE0, 0x00, 0x10]);
    out.extend(b"JFIF\0\x01\x01\x01\x00\x48\x00\x48\x00\x00");
    if adobe {
        out.extend([0xFF, 0xEE, 0x00, 0x0E]);
        out.extend(b"Adobe\x00\x64\x00\x00\x00\x00\x02");
    }
    let mut frame = vec![precision];
    frame.extend(height.to_be_bytes());
    frame.extend(width.to_be_bytes());
    frame.push(components);
    for id in 1..=components {
        frame.extend([id, 0x11, 0]);
    }
    out.extend([0xFF, 0xFF, 0xC0]);
    out.extend(((frame.len() + 2) as u16).to_be_bytes());
    out.extend(frame);
    out.extend([0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00]);
    out.extend([0x12, 0x34, 0xFF, 0x00, 0x56]);
    out.extend([0xFF, 0xD9]);
    out
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for index in 0..4 {
            if index <= chunk.len() {
                out.push(char::from(TABLE[(n >> (18 - 6 * index)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn image(url: &str, alt: &str, attributes: &[(&str, &str)]) -> Inline {
    Inline::image(
        Attr::new(
            "",
            vec![],
            attributes
                .iter()
                .map(|(key, value)| ((*key).into(), (*value).into()))
                .collect(),
        ),
        words(alt),
        Target::new(url, ""),
    )
}

fn media_context(files: &[(&str, &[u8])]) -> Context {
    let mut context = Context::pure();
    context.set_source_date_epoch(Some(1_700_000_000));
    for (path, contents) in files {
        context.media.insert(
            *path,
            MediaItem {
                mime_type: "application/octet-stream".into(),
                contents: contents.to_vec(),
            },
        );
    }
    context
}

fn render_with(document: &Pandoc, context: &mut Context) -> Vec<u8> {
    let pdf = write_embedded_pdf(document, &EmbeddedPdfOptions::default(), context).unwrap();
    check_structure(&pdf);
    pdf
}

/// Renders without PDF/A, so CMYK images can show.
fn render_without_pdfa(document: &Pandoc, context: &mut Context) -> Vec<u8> {
    let options = EmbeddedPdfOptions {
        standards: Some(vec![PdfStandard::Ua1]),
        ..EmbeddedPdfOptions::default()
    };
    let pdf = write_embedded_pdf(document, &options, context).unwrap();
    check_structure(&pdf);
    pdf
}

/// An image object of the file: its dictionary and its stream data.
struct ImageObject {
    dict: String,
    data: Vec<u8>,
}

/// Returns each image object of the file, soft masks included.
fn image_objects(pdf: &[u8]) -> Vec<ImageObject> {
    raw_streams(pdf)
        .into_iter()
        .filter(|stream| stream.dict.contains("/Subtype /Image"))
        .map(|stream| ImageObject {
            dict: stream.dict,
            data: pdf[stream.data].to_vec(),
        })
        .collect()
}

fn fallback_codes(context: &Context) -> Vec<String> {
    context
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.code.clone())
        .collect()
}

#[test]
fn compresses_content_streams_deterministically() {
    let blocks: Vec<Block> = (0..200)
        .map(|index| {
            para(&format!(
                "Paragraph {index} has some words that repeat often."
            ))
        })
        .collect();
    let document = doc(&[("title", meta_text("Compressed"))], blocks);
    let first = render_with(&document, &mut media_context(&[]));
    let second = render_with(&document, &mut media_context(&[]));
    assert_eq!(first, second, "the same input gives the same bytes");
    let streams: Vec<RawStream> = raw_streams(&first)
        .into_iter()
        .filter(|stream| stream.dict.ends_with(" /Filter /FlateDecode >>"))
        .collect();
    assert!(!streams.is_empty());
    let compressed: usize = streams.iter().map(|stream| stream.data.len()).sum();
    let raw: usize = streams
        .iter()
        .map(|stream| inflate(&first[stream.data.clone()]).len())
        .sum();
    assert!(
        compressed * 4 < raw,
        "compressed {compressed} bytes, raw {raw} bytes"
    );
    let uncompressed = raw_streams(&first)
        .into_iter()
        .filter(|stream| !stream.dict.contains("/Filter"))
        .count();
    assert_eq!(uncompressed, 1, "only the XMP metadata stays uncompressed");
}

#[test]
fn embeds_jpeg_images_without_change() {
    let gray = jpeg(8, 20, 10, 1, false);
    let cmyk = jpeg(8, 30, 15, 4, true);
    let mut context = media_context(&[
        ("rgb.jpg", RGB_JPEG),
        ("gray.jpg", &gray),
        ("cmyk.jpg", &cmyk),
    ]);
    let document = doc(
        &[],
        vec![
            Block::Para(vec![image("rgb.jpg", "RGB photo", &[])]),
            Block::Para(vec![image("gray.jpg", "Gray photo", &[])]),
            Block::Para(vec![image("cmyk.jpg", "CMYK photo", &[])]),
        ],
    );
    let pdf = render_without_pdfa(&document, &mut context);
    assert!(fallback_codes(&context).is_empty());
    let images = image_objects(&pdf);
    assert_eq!(images.len(), 3);
    let rgb = &images[0];
    assert!(
        rgb.dict
            .contains("/Width 16 /Height 12 /ColorSpace /DeviceRGB")
    );
    assert!(rgb.dict.contains("/BitsPerComponent 8 /Filter /DCTDecode"));
    assert_eq!(rgb.data, RGB_JPEG);
    assert!(
        images[1]
            .dict
            .contains("/Width 20 /Height 10 /ColorSpace /DeviceGray")
    );
    assert!(!images[1].dict.contains("/Decode"));
    assert!(images[2].dict.contains("/ColorSpace /DeviceCMYK"));
    assert!(images[2].dict.contains("/Decode [1 0 1 0 1 0 1 0]"));
    let body = text(&pdf);
    assert!(body.contains("/ProcSet [/PDF /Text /ImageB /ImageC]"));
    for name in ["/Im1", "/Im2", "/Im3"] {
        assert!(body.contains(&format!("{name} Do Q")), "{name}");
    }
    // A CMYK file without the Adobe segment keeps the normal decode.
    let plain = jpeg(8, 30, 15, 4, false);
    let mut context = media_context(&[("plain.jpg", &plain)]);
    let pdf = render_without_pdfa(
        &doc(&[], vec![Block::Para(vec![image("plain.jpg", "x", &[])])]),
        &mut context,
    );
    assert!(!image_objects(&pdf)[0].dict.contains("/Decode"));
}

#[test]
fn pdfa_shows_the_alt_text_for_cmyk_images() {
    let cmyk = jpeg(8, 30, 15, 4, true);
    let document = doc(
        &[],
        vec![
            Block::Para(vec![image("rgb.jpg", "RGB photo", &[])]),
            Block::Para(vec![image("cmyk.jpg", "CMYK photo", &[])]),
        ],
    );
    for standard in [PdfStandard::A2b, PdfStandard::A2u] {
        let mut context = media_context(&[("rgb.jpg", RGB_JPEG), ("cmyk.jpg", &cmyk)]);
        let options = EmbeddedPdfOptions {
            standards: Some(vec![standard]),
            ..EmbeddedPdfOptions::default()
        };
        let pdf = write_embedded_pdf(&document, &options, &mut context).unwrap();
        check_structure(&pdf);
        assert_eq!(fallback_codes(&context), ["W_PDF_PDFA_CMYK_IMAGE"]);
        let images = image_objects(&pdf);
        assert_eq!(images.len(), 1, "{standard:?}");
        assert!(images[0].dict.contains("/ColorSpace /DeviceRGB"));
        let body = text(&pdf);
        assert!(!body.contains("/DeviceCMYK"));
        assert!(body.contains("([CMYK photo]) Tj"));
    }
    // Without PDF/A, the CMYK image stays.
    let mut context = media_context(&[("rgb.jpg", RGB_JPEG), ("cmyk.jpg", &cmyk)]);
    let pdf = render_without_pdfa(&document, &mut context);
    assert!(fallback_codes(&context).is_empty());
    assert!(text(&pdf).contains("/ColorSpace /DeviceCMYK"));
}

#[test]
fn falls_back_to_alt_text_for_bad_images() {
    let mut truncated = RGB_JPEG.to_vec();
    truncated.truncate(40);
    let twelve_bit = jpeg(12, 20, 10, 3, false);
    let huge = jpeg(8, 9000, 10, 3, false);
    let two_components = jpeg(8, 20, 10, 2, false);
    let rows = vec![vec![0u8; 12]; 4];
    let mut interlaced = png_rows(4, 2, &rows, 0);
    interlaced[28] = 1; // The interlace byte of the header.
    let mut bomb = b"\x89PNG\r\n\x1a\n".to_vec();
    bomb.extend(png_chunk(b"IHDR", &[0, 0, 0, 4, 0, 0, 0, 4, 8, 2, 0, 0, 0]));
    bomb.extend(png_chunk(b"IDAT", &zlib(&vec![0u8; 8 << 20])));
    bomb.extend(png_chunk(b"IEND", b""));
    let mut cut_chunk = png_rows(4, 2, &rows, 0);
    cut_chunk.truncate(cut_chunk.len() - 20);
    let wide_png = png(9000, 1, 8, 0, &[0u8; 9001], &[]);
    let cases: [(&str, &[u8]); 9] = [
        ("truncated.jpg", &truncated),
        ("twelve.jpg", &twelve_bit),
        ("huge.jpg", &huge),
        ("two.jpg", &two_components),
        ("interlaced.png", &interlaced),
        ("bomb.png", &bomb),
        ("cut.png", &cut_chunk),
        ("wide.png", &wide_png),
        ("text.png", b"not an image"),
    ];
    let mut context = media_context(&cases);
    let mut blocks: Vec<Block> = cases
        .iter()
        .map(|(name, _)| Block::Para(vec![image(name, &format!("alt {name}"), &[])]))
        .collect();
    blocks.push(Block::Para(vec![image("missing.png", "", &[])]));
    let pdf = render_with(&doc(&[], blocks), &mut context);
    assert!(image_objects(&pdf).is_empty());
    let body = text(&pdf);
    for (name, _) in &cases {
        assert!(body.contains(&format!("([alt {name}]) Tj")), "{name}");
    }
    assert!(body.contains("([image]) Tj"), "an image without alt text");
    let codes = fallback_codes(&context);
    assert_eq!(codes.len(), cases.len() + 1);
    assert!(codes.iter().all(|code| code == "W_PDF_IMAGE_FALLBACK"));
    let messages: Vec<String> = context
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    for (needle, name) in [
        ("truncated", "truncated.jpg"),
        ("12-bit", "twelve.jpg"),
        ("9000 x 10", "huge.jpg"),
        ("interlaced", "interlaced.png"),
        ("longer than the header allows", "bomb.png"),
        ("truncated chunk", "cut.png"),
        ("9000 x 1", "wide.png"),
        ("not a JPEG or PNG", "text.png"),
    ] {
        assert!(
            messages
                .iter()
                .any(|message| message.contains(name) && message.contains(needle)),
            "{name}: {messages:?}"
        );
    }
}

#[test]
fn decodes_png_color_types_depths_and_filters() {
    // RGB with each filter type: the decoded samples match the source.
    let rgb_rows: Vec<Vec<u8>> = (0..5u8)
        .map(|y| {
            (0..12u8)
                .map(|i| i.wrapping_mul(37).wrapping_add(y * 11))
                .collect()
        })
        .collect();
    let expected_rgb: Vec<u8> = rgb_rows.concat();
    for filter in 0..=4 {
        let file = png_rows(4, 2, &rgb_rows, filter);
        let mut context = media_context(&[("rgb.png", &file)]);
        let pdf = render_with(
            &doc(&[], vec![Block::Para(vec![image("rgb.png", "rgb", &[])])]),
            &mut context,
        );
        let images = image_objects(&pdf);
        assert_eq!(images.len(), 1, "filter {filter}");
        assert!(
            images[0]
                .dict
                .contains("/Width 4 /Height 5 /ColorSpace /DeviceRGB")
        );
        assert!(images[0].dict.contains("/Filter /FlateDecode"));
        assert!(!images[0].dict.contains("/SMask"));
        assert_eq!(inflate(&images[0].data), expected_rgb, "filter {filter}");
    }

    let decoded = |file: &[u8]| -> (Vec<ImageObject>, Vec<Vec<u8>>) {
        let mut context = media_context(&[("x.png", file)]);
        let pdf = render_with(
            &doc(&[], vec![Block::Para(vec![image("x.png", "x", &[])])]),
            &mut context,
        );
        assert!(
            fallback_codes(&context).is_empty(),
            "{:?}",
            context.diagnostics()
        );
        let images = image_objects(&pdf);
        let data = images.iter().map(|image| inflate(&image.data)).collect();
        (images, data)
    };

    // RGBA: the color samples and a soft mask with the alpha samples.
    let rgba = png_rows(2, 6, &[vec![10, 20, 30, 0, 40, 50, 60, 128]], 1);
    let (images, data) = decoded(&rgba);
    assert_eq!(images.len(), 2);
    assert!(
        images[0].dict.contains("/ColorSpace /DeviceRGB") && images[0].dict.contains("/SMask ")
    );
    assert!(images[1].dict.contains("/ColorSpace /DeviceGray"));
    assert_eq!(data[0], [10, 20, 30, 40, 50, 60]);
    assert_eq!(data[1], [0, 128]);

    // RGBA with only opaque pixels needs no soft mask.
    let (images, _) = decoded(&png_rows(1, 6, &[vec![1, 2, 3, 255]], 0));
    assert_eq!(images.len(), 1);

    // Gray and gray with alpha.
    let (images, data) = decoded(&png_rows(3, 0, &[vec![0, 128, 255]], 4));
    assert!(images[0].dict.contains("/ColorSpace /DeviceGray"));
    assert_eq!(data[0], [0, 128, 255]);
    let (images, data) = decoded(&png_rows(2, 4, &[vec![7, 255, 9, 0]], 3));
    assert_eq!(images.len(), 2);
    assert_eq!(
        (data[0].as_slice(), data[1].as_slice()),
        (&[7, 9][..], &[255, 0][..])
    );

    // Gray at 1, 2 and 4 bits scales to 8 bits.
    let (_, data) = decoded(&png(8, 1, 1, 0, &[0, 0b1010_0000], &[]));
    assert_eq!(data[0], [255, 0, 255, 0, 0, 0, 0, 0]);
    let (_, data) = decoded(&png(4, 1, 2, 0, &[0, 0b0001_1011], &[]));
    assert_eq!(data[0], [0, 85, 170, 255]);
    let (_, data) = decoded(&png(2, 1, 4, 0, &[0, 0xF0], &[]));
    assert_eq!(data[0], [255, 0]);

    // Gray with a transparent key value.
    let (images, data) = decoded(&png(2, 1, 8, 0, &[0, 5, 6], &[(b"tRNS", &[0, 6])]));
    assert_eq!(images.len(), 2);
    assert_eq!(data[1], [255, 0]);

    // Indexed color at 2 bits with a palette and transparency.
    let palette = [255, 0, 0, 0, 255, 0, 0, 0, 255];
    let (images, data) = decoded(&png(
        3,
        1,
        2,
        3,
        &[0, 0b0001_1000],
        &[(b"PLTE", &palette), (b"tRNS", &[255, 0])],
    ));
    assert_eq!(images.len(), 2);
    assert_eq!(data[0], [255, 0, 0, 0, 255, 0, 0, 0, 255]);
    assert_eq!(data[1], [255, 0, 255]);

    // 16-bit RGB keeps the high byte, and an RGB key value makes alpha.
    let (images, data) = decoded(&png(
        2,
        1,
        16,
        2,
        &[0, 0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0, 1, 0, 2, 0, 3],
        &[(b"tRNS", &[0, 1, 0, 2, 0, 3])],
    ));
    assert_eq!(images.len(), 2);
    assert_eq!(data[0], [0x12, 0x56, 0x9A, 0, 0, 0]);
    assert_eq!(data[1], [255, 0]);

    // 16-bit gray with alpha.
    let (_, data) = decoded(&png(1, 1, 16, 4, &[0, 0xAB, 0xCD, 0x80, 0x00], &[]));
    assert_eq!(
        (data[0].as_slice(), data[1].as_slice()),
        (&[0xAB][..], &[0x80][..])
    );

    // An index outside the palette is an error.
    let mut context =
        media_context(&[("bad.png", &png(1, 1, 8, 3, &[0, 9], &[(b"PLTE", &palette)]))]);
    let pdf = render_with(
        &doc(&[], vec![Block::Para(vec![image("bad.png", "bad", &[])])]),
        &mut context,
    );
    assert!(image_objects(&pdf).is_empty());
    assert!(text(&pdf).contains("([bad]) Tj"));
}

#[test]
fn shares_one_object_for_identical_images() {
    let file = png_rows(2, 2, &[vec![1, 2, 3, 4, 5, 6]], 0);
    let uri = format!("data:image/png;base64,{}", base64(&file));
    let mut context = media_context(&[("logo.png", &file)]);
    let document = doc(
        &[],
        vec![
            Block::Para(vec![image("logo.png", "Logo", &[("width", "1in")])]),
            Block::Para(vec![image(&uri, "Logo again", &[("width", "1in")])]),
            Block::Para(vec![image("logo.png", "Logo three", &[("width", "1in")])]),
        ],
    );
    let pdf = render_with(&document, &mut context);
    assert_eq!(image_objects(&pdf).len(), 1);
    let body = text(&pdf);
    assert_eq!(body.matches("/Im1 Do Q").count(), 3);
    assert!(!body.contains("/Im2"));
}

#[test]
fn sizes_images_from_attributes_and_the_page() {
    let mut context = media_context(&[("photo.jpg", RGB_JPEG)]);
    let document = doc(
        &[],
        vec![
            Block::Para(vec![image("photo.jpg", "natural", &[])]),
            Block::Para(vec![image("photo.jpg", "two inches", &[("width", "2in")])]),
            Block::Para(vec![image("photo.jpg", "half", &[("width", "50%")])]),
            Block::Para(vec![image("photo.jpg", "pixels", &[("height", "96px")])]),
            Block::Para(vec![image("photo.jpg", "too wide", &[("width", "20in")])]),
        ],
    );
    let pdf = render_with(&document, &mut context);
    let body = text(&pdf);
    // The fixture is 16 x 12 pixels at 72 dpi, so 16 x 12 points.
    for size in [
        "q 16 0 0 12 ",
        "q 144 0 0 108 ",
        "q 234 0 0 175.5 ",
        "q 96 0 0 72 ",
        "q 468 0 0 351 ",
    ] {
        assert!(body.contains(size), "{size}");
    }
    // Each figure is centered in the 468-point content width.
    assert!(body.contains("q 16 0 0 12 298 "));
}

#[test]
fn moves_a_tall_figure_to_the_next_page_and_fits_it_to_the_page() {
    // A gray PNG of 1 x 10 pixels: 1 x 10 points at its natural size.
    let tall_png = png_rows(1, 0, &vec![vec![128]; 10], 0);
    let mut blocks: Vec<Block> = (0..25)
        .map(|_| para("Some words for the first page."))
        .collect();
    blocks.push(Block::Para(vec![image(
        "tall.png",
        "tall",
        &[("height", "400pt")],
    )]));
    blocks.push(Block::Para(vec![image(
        "tall.png",
        "taller than a page",
        &[("height", "2000pt")],
    )]));
    let mut context = media_context(&[("tall.png", &tall_png)]);
    let pdf = render_with(&doc(&[], blocks), &mut context);
    let streams = content_streams(&pdf);
    assert!(!streams[0].contains(" Do Q"), "the figure leaves page 1");
    let tall = streams
        .iter()
        .position(|s| s.contains("q 40 0 0 400 "))
        .unwrap();
    assert!(tall >= 1);
    // The page has 648 points of height between the margins.
    let fitted = streams
        .iter()
        .position(|s| s.contains("q 64.8 0 0 648 "))
        .expect("the tall figure scales to the page height");
    assert!(fitted > tall);
    for stream in &streams {
        for line in stream.lines().filter(|line| line.ends_with(" Do Q")) {
            let numbers: Vec<f64> = line
                .split_whitespace()
                .filter_map(|word| word.parse().ok())
                .collect();
            let (h, y) = (numbers[3], numbers[5]);
            assert!(y >= 71.99 && y + h <= 720.01, "inside the margins: {line}");
        }
    }
}

#[test]
fn loads_images_from_files_data_uris_and_respects_the_sandbox() {
    let file = png_rows(1, 0, &[vec![200]], 0);
    let host = PureHost {
        files: BTreeMap::from([("pics/dot.png".into(), file.clone())]),
        ..PureHost::default()
    };
    let mut context = Context::new(Box::new(host));
    context.state.resource_path = vec!["pics".into()];
    let uri = format!("data:image/jpeg;base64,{}", base64(RGB_JPEG));
    let document = doc(
        &[],
        vec![
            Block::Para(vec![image("dot.png", "dot", &[])]),
            Block::Para(vec![image(&uri, "inline jpeg", &[])]),
        ],
    );
    let pdf = render_with(&document, &mut context);
    assert_eq!(image_objects(&pdf).len(), 2);

    let host = PureHost::sandboxed();
    let mut context = Context::new(Box::new(host));
    let document = doc(
        &[],
        vec![Block::Para(vec![image(
            "https://example.org/a.png",
            "remote",
            &[],
        )])],
    );
    let pdf = render_with(&document, &mut context);
    assert!(image_objects(&pdf).is_empty());
    assert!(text(&pdf).contains("([remote]) Tj"));
    assert!(context.diagnostics()[0].message.contains("sandbox"));

    // A file larger than the resource limit falls back.
    let mut context = media_context(&[("photo.jpg", RGB_JPEG)]);
    context.limits.max_resource_size = 100;
    let pdf = render_with(
        &doc(&[], vec![Block::Para(vec![image("photo.jpg", "big", &[])])]),
        &mut context,
    );
    assert!(image_objects(&pdf).is_empty());
    assert!(text(&pdf).contains("([big]) Tj"));
}

#[test]
fn keeps_small_images_in_the_text_line() {
    let mut context = media_context(&[("photo.jpg", RGB_JPEG)]);
    let mut inlines = words("An icon");
    inlines.push(Inline::Space);
    inlines.push(image("photo.jpg", "icon", &[("height", "10pt")]));
    inlines.push(Inline::Space);
    inlines.extend(words("in the text, then a big one"));
    inlines.push(Inline::Space);
    inlines.push(image("photo.jpg", "big", &[("height", "100pt")]));
    inlines.push(Inline::Space);
    inlines.extend(words("and more text."));
    let pdf = render_with(&doc(&[], vec![Block::Para(inlines)]), &mut context);
    let body = text(&pdf);
    assert!(body.contains("q 13.33 0 0 10 "), "the icon keeps its size");
    assert!(body.contains("q 133.33 0 0 100 "));
    let icon = body.find("q 13.33 0 0 10 ").unwrap();
    let before = body.find("(An icon ) Tj").unwrap();
    let after = body.find("( in the text, then a big one) Tj").unwrap();
    assert!(before < icon && icon < after);
    // The big image is on its own line between the two text runs.
    let big = body.find("q 133.33 0 0 100 ").unwrap();
    let more = body.find("(and more text.) Tj").unwrap();
    assert!(after < big && big < more);
}

/// Checks that each marked-content sequence of a content stream closes
/// and that sequences do not nest. Returns the number of `BDC` sequences.
fn check_marked_content(stream: &str) -> usize {
    let mut depth = 0usize;
    let mut tagged = 0;
    for line in stream.lines() {
        if line.ends_with(" BDC") || line.ends_with(" BMC") {
            assert_eq!(depth, 0, "nested marked content: {line}");
            depth += 1;
            if line.contains("/MCID ") {
                tagged += 1;
            }
        } else if line == "EMC" {
            assert_eq!(depth, 1, "EMC without BDC or BMC");
            depth -= 1;
        } else if !line.is_empty() {
            assert_eq!(depth, 1, "content outside marked content: {line}");
        }
    }
    assert_eq!(depth, 0, "unclosed marked content");
    tagged
}

#[test]
fn writes_a_tagged_structure_tree_for_pdf_ua() {
    let file = png_rows(2, 6, &[vec![10, 20, 30, 0, 40, 50, 60, 128]], 0);
    let mut context = media_context(&[("logo.png", &file), ("photo.jpg", RGB_JPEG)]);
    let mut document = rich_document();
    document.blocks.push(Block::Para(vec![image(
        "photo.jpg",
        "A photo of a test card",
        &[("width", "2in")],
    )]));
    document.blocks.push(Block::figure(
        Attr::new("fig", vec![], vec![]),
        Caption {
            short: None,
            long: vec![Block::Plain(words("The logo."))],
        },
        vec![Block::Plain(vec![image("logo.png", "Company logo", &[])])],
    ));
    let pdf = render_with(&document, &mut context);
    let body = text(&pdf);
    for needle in [
        "/MarkInfo << /Marked true >>",
        "/Lang (de-DE)",
        "/ViewerPreferences << /DisplayDocTitle true >>",
        "/Type /StructTreeRoot",
        "/ParentTree ",
        "/ParentTreeNextKey ",
        "/StructParents 0 /Tabs /S",
        "/Type /Metadata /Subtype /XML",
        "<pdfuaid:part>1</pdfuaid:part>",
        "<dc:language><rdf:Bag><rdf:li>de-DE</rdf:li></rdf:Bag></dc:language>",
        "<xmp:CreateDate>2023-11-14T22:13:20Z</xmp:CreateDate>",
        "/S /Document",
        "/S /H1",
        "/S /H2",
        "/S /P",
        "/S /L ",
        "/S /LI",
        "/S /Lbl",
        "/S /LBody",
        "/S /Table",
        "/S /TR",
        "/S /TH",
        "/S /TD",
        "/S /BlockQuote",
        "/S /Code",
        "/S /Div",
        "/S /Note",
        "/S /Caption",
        "/S /Link",
        "/Type /OBJR",
        "/O /Table /Scope /Column",
        "/Artifact <</Type /Pagination /Subtype /Footer>> BDC",
        "/Artifact BMC",
    ] {
        assert!(body.contains(needle), "{needle}");
    }
    assert!(body.contains("/S /Figure /P "));
    for alt in ["A photo of a test card", "Company logo"] {
        assert!(body.contains(&format!("/Alt {}", utf16_hex(alt))), "{alt}");
    }
    assert!(body.contains("/O /Layout /Placement /Block /BBox ["));
    assert!(body.contains("/Metadata ") && body.contains("/StructTreeRoot "));
    assert!(!body.contains("/RoleMap"), "standard tags need no role map");

    // Each page has balanced marked content, and the parent tree has one
    // entry for each marked-content identifier of the page.
    let streams = content_streams(&pdf);
    let nums_start = body.find("/Nums [").unwrap();
    let nums = &body[nums_start..body[nums_start..].find(" ] >>").unwrap() + nums_start];
    for (page, stream) in streams.iter().enumerate() {
        let tagged = check_marked_content(stream);
        let entry = nums
            .split(&format!(" {page} ["))
            .nth(1)
            .and_then(|rest| rest.split(']').next())
            .unwrap();
        assert_eq!(entry.matches(" 0 R").count(), tagged, "page {page}");
    }
    // Each link annotation has a parent tree key and a description.
    let annots = body.matches("/Subtype /Link").count();
    assert_eq!(body.matches("/StructParent ").count(), annots);
    assert_eq!(body.matches("/Contents <FEFF").count(), annots);
}

#[test]
fn marks_repeated_table_headers_as_artifacts() {
    let cell = |text: &str| Cell {
        attr: Attr::default(),
        align: Alignment::AlignDefault,
        row_span: 1,
        col_span: 1,
        content: vec![Block::Plain(words(text))],
    };
    let row = |left: &str, right: &str| Row {
        attr: Attr::default(),
        cells: vec![cell(left), cell(right)],
    };
    let table = Table {
        attr: Attr::default(),
        caption: Caption::default(),
        col_specs: vec![
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidthDefault,
            };
            2
        ],
        head: TableHead {
            attr: Attr::default(),
            rows: vec![row("Key", "Value")],
        },
        bodies: vec![TableBody {
            attr: Attr::default(),
            row_head_columns: 0,
            head: vec![],
            body: (0..80)
                .map(|index| row(&format!("r{index}"), "v"))
                .collect(),
        }],
        foot: TableFoot::default(),
    };
    let pdf = render(&doc(&[], vec![Block::Table(Box::new(table))]));
    let body = text(&pdf);
    assert!(page_count(&pdf) >= 2);
    assert_eq!(
        body.matches("/S /TH").count(),
        2,
        "one header row in the tree"
    );
    assert_eq!(body.matches("/S /TR").count(), 81);
    for stream in content_streams(&pdf).iter().skip(1) {
        let key = stream.find("(Key) Tj").expect("the header repeats");
        let open = stream[..key].rfind("BMC").unwrap();
        let tagged = stream[..key].rfind("BDC").unwrap_or(0);
        assert!(open > tagged, "the repeated header is an artifact");
        check_marked_content(stream);
    }
}

/// Writes sample files for external validators when
/// `WEAVON_PDF_SAMPLE_DIR` names a directory.
#[test]
fn writes_sample_files_for_external_validators() {
    let Ok(directory) = std::env::var("WEAVON_PDF_SAMPLE_DIR") else {
        return;
    };
    let file = png_rows(
        3,
        6,
        &[
            vec![255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0],
            vec![9, 9, 9, 255, 90, 90, 90, 255, 200, 200, 200, 64],
        ],
        4,
    );
    let mut context = media_context(&[("rgba.png", &file), ("photo.jpg", RGB_JPEG)]);
    let mut document = rich_document();
    document.blocks.push(Block::Para(vec![image(
        "photo.jpg",
        "A JPEG photo",
        &[("width", "2in")],
    )]));
    document.blocks.push(Block::Para(vec![image(
        "rgba.png",
        "An RGBA PNG",
        &[("width", "1in")],
    )]));
    let pdf = render_with(&document, &mut context);
    std::fs::write(format!("{directory}/sample.pdf"), pdf).unwrap();
}

/// Returns the numbers of the file that are not finite: `inf`, `-inf` or
/// `NaN` as a PDF token.
fn non_finite_tokens(body: &str) -> Vec<String> {
    body.split(|c: char| c.is_whitespace() || "[]<>()/".contains(c))
        .filter(|token| {
            let token = token.trim_start_matches(['-', '+']).to_ascii_lowercase();
            token == "inf" || token == "nan" || token == "infinity"
        })
        .map(str::to_owned)
        .collect()
}

fn table_of(head: Vec<Vec<Block>>, body: Vec<Vec<Vec<Block>>>) -> Block {
    let row = |cells: Vec<Vec<Block>>| Row {
        attr: Attr::default(),
        cells: cells
            .into_iter()
            .map(|content| Cell {
                attr: Attr::default(),
                align: Alignment::AlignDefault,
                row_span: 1,
                col_span: 1,
                content,
            })
            .collect(),
    };
    let columns = head.len();
    Block::Table(Box::new(Table {
        attr: Attr::default(),
        caption: Caption::default(),
        col_specs: vec![
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidthDefault,
            };
            columns
        ],
        head: TableHead {
            attr: Attr::default(),
            rows: vec![row(head)],
        },
        bodies: vec![TableBody {
            attr: Attr::default(),
            row_head_columns: 0,
            head: vec![],
            body: body.into_iter().map(row).collect(),
        }],
        foot: TableFoot::default(),
    }))
}

#[test]
fn extreme_image_sizes_keep_every_number_finite() {
    let file = png_rows(10, 0, &vec![vec![0u8; 10]; 20], 0);
    let mut context = media_context(&[("tall.png", &file)]);
    let sized = |alt: &str, attributes: &[(&str, &str)]| {
        Block::Para(vec![image("tall.png", alt, attributes)])
    };
    let cell_image = |attributes: &[(&str, &str)]| {
        vec![Block::Plain(vec![
            image("tall.png", "cell", attributes),
            image("tall.png", "cell", attributes),
        ])]
    };
    let huge = [("width", "1e308"), ("height", "10")];
    let document = doc(
        &[],
        vec![
            sized("huge width", &[("width", "1e308")]),
            sized("huge height", &[("height", "1e308")]),
            sized("infinite width", &[("width", "inf")]),
            sized("zero height", &[("height", "0")]),
            sized("both huge", &[("width", "1e308"), ("height", "1e308")]),
            table_of(
                vec![cell_image(&huge), cell_image(&huge)],
                vec![vec![cell_image(&huge), vec![Block::Plain(words("text"))]]],
            ),
            para("After the images."),
        ],
    );
    let pdf = render_with(&document, &mut context);
    let body = text(&pdf);
    assert_eq!(non_finite_tokens(&body), Vec::<String>::new());
    assert!(
        body.contains("(After the images.) Tj"),
        "the text after the images"
    );
    // `inf` and `0` are not valid lengths, so these images keep their
    // natural size of 10 x 20 points.
    assert!(body.contains("q 10 0 0 20 "), "natural size");
    assert!(fallback_codes(&context).is_empty());
}

/// Builds a PNG file that has only a header and a cut zlib stream.
fn cut_png(width: u32, height: u32, color_type: u8, tag: u32) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = width.to_be_bytes().to_vec();
    header.extend(height.to_be_bytes());
    header.extend([8, color_type, 0, 0, 0]);
    out.extend(png_chunk(b"IHDR", &header));
    // A different ancillary chunk for each file gives different bytes.
    out.extend(png_chunk(b"tEXt", &tag.to_be_bytes()));
    out.extend(png_chunk(b"IDAT", &[0x78, 0x9C]));
    out.extend(png_chunk(b"IEND", b""));
    out
}

#[test]
fn many_broken_pngs_fall_back_quickly_within_the_decode_budget() {
    let first = cut_png(4096, 4096, 0, 0);
    assert!(first.len() < 80, "the file has {} bytes", first.len());
    let broken: Vec<Vec<u8>> = (0..300).map(|tag| cut_png(4096, 4096, 0, tag)).collect();
    let names: Vec<String> = (0..300).map(|index| format!("cut{index}.png")).collect();
    let files: Vec<(&str, &[u8])> = names
        .iter()
        .map(String::as_str)
        .zip(broken.iter().map(Vec::as_slice))
        .collect();
    let mut context = media_context(&files);
    let images: Vec<Inline> = names
        .iter()
        .map(|name| image(name, &format!("alt {name}"), &[]))
        .collect();
    let started = Instant::now();
    let pdf = render_with(&doc(&[], vec![Block::Para(images)]), &mut context);
    let elapsed = started.elapsed();
    assert!(elapsed.as_secs() < 10, "{elapsed:?}");
    assert!(image_objects(&pdf).is_empty());
    assert!(text(&pdf).contains("cut299.png]) Tj"), "the last alt text");
    let messages: Vec<String> = context
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    assert_eq!(messages.len(), 300);
    assert!(messages[0].contains("data is corrupt"), "{}", messages[0]);
    // Each file asks for 32 MiB of decoded bytes, so after a few files the
    // decode budget of the document is used and the rest stop at once.
    assert!(
        messages[299].contains("tried to decode more than"),
        "{}",
        messages[299]
    );
}

#[test]
fn stops_trying_image_sources_after_the_attempt_limit() {
    let names: Vec<String> = (0..1100).map(|index| format!("bad{index}.png")).collect();
    let files: Vec<(&str, &[u8])> = names
        .iter()
        .map(|name| (name.as_str(), &b"not an image"[..]))
        .collect();
    let mut context = media_context(&files);
    let images: Vec<Inline> = names.iter().map(|name| image(name, "x", &[])).collect();
    render_with(&doc(&[], vec![Block::Para(images)]), &mut context);
    let messages: Vec<String> = context
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    assert_eq!(messages.len(), 1025, "1024 sources and one summary");
    assert!(messages[1024].contains("more than 1024 image sources"));
}

#[test]
fn png_limits_apply_before_the_image_data_is_copied() {
    // The header asks for 8192 x 8192 16-bit RGBA pixels: 512 MiB.
    let mut huge = b"\x89PNG\r\n\x1a\n".to_vec();
    huge.extend(png_chunk(
        b"IHDR",
        &[0, 0, 32, 0, 0, 0, 32, 0, 16, 6, 0, 0, 0],
    ));
    huge.extend(png_chunk(b"IDAT", &vec![0u8; 1 << 20]));
    huge.extend(png_chunk(b"IEND", b""));
    // A 4 x 4 RGB image needs 52 bytes, so 64 KiB of image data is too long.
    let mut long = b"\x89PNG\r\n\x1a\n".to_vec();
    long.extend(png_chunk(b"IHDR", &[0, 0, 0, 4, 0, 0, 0, 4, 8, 2, 0, 0, 0]));
    long.extend(png_chunk(b"IDAT", &vec![0u8; 64 << 10]));
    long.extend(png_chunk(b"IEND", b""));
    // The transparency chunk must come before the image data.
    let rows = vec![vec![0u8; 12]; 4];
    let good = png_rows(4, 2, &rows, 0);
    let mut late = good[..good.len() - 12].to_vec();
    late.extend(png_chunk(b"tRNS", &[0, 0, 0, 0, 0, 0]));
    late.extend(png_chunk(b"IEND", b""));
    let mut no_header = b"\x89PNG\r\n\x1a\n".to_vec();
    no_header.extend(png_chunk(b"IDAT", &zlib(&[0u8; 13])));
    no_header.extend(png_chunk(b"IEND", b""));
    let cases: [(&str, &[u8], &str); 4] = [
        ("huge.png", &huge, "needs more than"),
        ("long.png", &long, "longer than the header allows"),
        ("late.png", &late, "after the image data"),
        (
            "noheader.png",
            &no_header,
            "does not start with a header chunk",
        ),
    ];
    let files: Vec<(&str, &[u8])> = cases
        .iter()
        .map(|(name, bytes, _)| (*name, *bytes))
        .collect();
    let mut context = media_context(&files);
    let blocks = cases
        .iter()
        .map(|(name, _, _)| Block::Para(vec![image(name, "alt", &[])]))
        .collect();
    let pdf = render_with(&doc(&[], blocks), &mut context);
    assert!(image_objects(&pdf).is_empty());
    let messages: Vec<String> = context
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    for (name, _, needle) in cases {
        assert!(
            messages
                .iter()
                .any(|message| message.contains(name) && message.contains(needle)),
            "{name}: {messages:?}"
        );
    }
}

#[test]
fn unresolved_internal_links_make_no_link_element() {
    let document = doc(
        &[],
        vec![
            header(1, "here", "Here"),
            Block::Para(vec![link("#does-not-exist", "broken")]),
            Block::Para(vec![link("#here", "working")]),
        ],
    );
    let pdf = render(&document);
    let body = text(&pdf);
    assert_eq!(body.matches("/S /Link").count(), 1, "only the working link");
    assert_eq!(body.matches("/Type /OBJR").count(), 1);
    assert_eq!(body.matches("/Subtype /Link").count(), 1);
    assert!(body.contains("/S /Span"), "the broken link is a span");
}

#[test]
fn repeated_table_headers_make_no_extra_figure_elements() {
    let file = png_rows(2, 0, &[vec![0u8, 255]], 0);
    let mut context = media_context(&[("logo.png", &file)]);
    let head = vec![
        vec![Block::Plain(vec![image("logo.png", "Logo", &[])])],
        vec![Block::Plain(words("Value"))],
    ];
    let body_rows = (0..120)
        .map(|index| {
            vec![
                vec![Block::Plain(words(&format!("r{index}")))],
                vec![Block::Plain(words("v"))],
            ]
        })
        .collect();
    let pdf = render_with(&doc(&[], vec![table_of(head, body_rows)]), &mut context);
    assert!(page_count(&pdf) >= 3);
    let body = text(&pdf);
    assert_eq!(
        body.matches("/S /Figure").count(),
        1,
        "one figure in the tree"
    );
}

// Wave 3A-2: the production embedded engine.

use weavon_core::{Host, ProcessOutput, ProcessRequest, Text};
use weavon_pdf::{PDF_FALLBACK_DOCUMENT_CODE, PdfFallbackMode, PdfPreset, PdfStandard};

fn codes(context: &Context) -> Vec<String> {
    context
        .diagnostics()
        .iter()
        .map(|d| d.code.clone())
        .collect()
}

fn math(kind: weavon_ast::MathType, tex: &str) -> Inline {
    Inline::Math(kind, tex.into())
}

fn raw_html(text: &str) -> Inline {
    Inline::raw_inline(Format::new("html"), text.into())
}

/// The bytes of a font pack from the source directory of the font tools,
/// if it is there.
fn pack(name: &str) -> Option<Vec<u8>> {
    std::fs::read(format!("/tmp/weavon-fonts-src/{name}")).ok()
}

/// A native-mode context whose user data directory has font packs.
fn context_with_packs(packs: &[(&str, Vec<u8>)], native: bool) -> Context {
    let mut host = PureHost::default();
    for (name, bytes) in packs {
        host.files
            .insert(format!("/data/fonts/{name}").into(), bytes.clone());
    }
    let mode = if native {
        CompatMode::Native
    } else {
        CompatMode::Pandoc3_13
    };
    let mut context = Context::new(Box::new(host)).with_compat(mode);
    context.state.user_data_dir = Some("/data".into());
    context.set_source_date_epoch(Some(1_700_000_000));
    context
}

#[test]
fn embeds_latin_greek_and_hebrew_with_bidi_order() {
    let mut context = Context::pure();
    let pdf = write_embedded_pdf(
        &doc(
            &[],
            vec![
                para("\u{141}\u{f3}d\u{17a} \u{395}\u{3bb}\u{3bb}\u{3b7}\u{3bd}\u{3b9}\u{3ba}\u{3ac}"),
                para("Hello \u{5e9}\u{5dc}\u{5d5}\u{5dd} world"),
            ],
        ),
        &EmbeddedPdfOptions::default(),
        &mut context,
    )
    .unwrap();
    check_structure(&pdf);
    let body = text(&pdf);
    assert!(body.contains(
        "(\u{141}\u{f3}d\u{17a} \u{395}\u{3bb}\u{3bb}\u{3b7}\u{3bd}\u{3b9}\u{3ba}\u{3ac}) Tj"
    ));
    // The Hebrew run draws right to left between the two Latin runs.
    let hello = body.find("(Hello ) Tj").expect("the first run");
    let hebrew = body
        .find("(\u{5dd}\u{5d5}\u{5dc}\u{5e9}) Tj")
        .expect("the Hebrew run in visual order");
    let world = body.find("( world) Tj").expect("the last run");
    assert!(hello < hebrew && hebrew < world);
    assert!(context.diagnostics().is_empty(), "{:?}", codes(&context));
}

#[test]
fn missing_glyphs_and_complex_scripts_warn_once() {
    let mut context = Context::pure();
    let pdf = write_embedded_pdf(
        &doc(
            &[],
            vec![
                para("\u{645}\u{631}\u{62d}\u{628}\u{627} \u{4E2D}\u{6587}"),
                para("\u{645}\u{631}\u{62d}\u{628}\u{627} \u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947}"),
            ],
        ),
        &EmbeddedPdfOptions::default(),
        &mut context,
    )
    .unwrap();
    check_structure(&pdf);
    let diagnostics = context.diagnostics();
    let shaper: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "W_PDF_SCRIPT_NEEDS_SHAPER")
        .collect();
    assert_eq!(shaper.len(), 1);
    assert!(shaper[0].message.contains("Devanagari"));
    let missing: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.code == "W_PDF_GLYPH_MISSING")
        .collect();
    let helps: Vec<&str> = missing.iter().filter_map(|d| d.help.as_deref()).collect();
    assert!(
        helps
            .iter()
            .any(|h| h.contains("weavon setup --fonts arabic")),
        "{helps:?}"
    );
    assert!(
        helps.iter().any(|h| h.contains("weavon setup --fonts cjk")),
        "{helps:?}"
    );
    // PDF/A forbids `.notdef`, so each missing glyph is a `?`.
    assert!(text(&pdf).contains("(?? ??) Tj") || text(&pdf).contains("??"));
}

#[test]
fn loads_font_packs_only_in_native_mode() {
    let (Some(kosugi), Some(naskh)) = (pack("Kosugi-Regular.ttf"), pack("DroidNaskh-Regular.ttf"))
    else {
        eprintln!("skipped: the font packs are not in /tmp/weavon-fonts-src");
        return;
    };
    let packs = [
        ("Kosugi-Regular.ttf", kosugi),
        ("DroidNaskh-Regular.ttf", naskh),
    ];
    let cjk = "\u{65E5}\u{672C}\u{8A9E}\u{306E}\u{6587}\u{7AE0}\u{3002}".repeat(12);
    let document = doc(
        &[],
        vec![
            para(&cjk),
            para("\u{633}\u{644}\u{627}\u{645} \u{639}\u{644}\u{64a}\u{643}\u{645}"),
        ],
    );
    let mut context = context_with_packs(&packs, true);
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    check_structure(&pdf);
    assert!(context.diagnostics().is_empty(), "{:?}", codes(&context));
    let body = text(&pdf);
    assert_eq!(
        body.matches("/FontFile2 ").count(),
        3,
        "Arimo, Kosugi and Droid Naskh"
    );
    assert!(body.contains("+Kosugi-Regular") && body.contains("+DroidArabicNaskh"));
    // CJK text without spaces wraps at the UAX #14 opportunities.
    let lines = body.matches("\u{65E5}\u{672C}").count();
    assert!(lines >= 12, "{lines}");
    let cjk_lines = content_streams(&pdf)[0]
        .lines()
        .filter(|line| line.contains('\u{65E5}'))
        .count();
    assert!(cjk_lines >= 2, "{cjk_lines} lines");

    // Compat mode never reads the font packs.
    let mut context = context_with_packs(&packs, false);
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    assert_eq!(text(&pdf).matches("/FontFile2 ").count(), 1);
    assert!(codes(&context).contains(&"W_PDF_GLYPH_MISSING".to_owned()));
}

#[test]
fn embeds_a_cff_font_whole_with_a_warning() {
    let Some(stix) = pack("STIXTwoMath-Regular.otf") else {
        eprintln!("skipped: STIX Two Math is not in /tmp/weavon-fonts-src");
        return;
    };
    let mut context = context_with_packs(&[("STIXTwoMath-Regular.otf", stix)], true);
    let pdf = write_embedded_pdf(
        &doc(&[], vec![para("A \u{2A0C} \u{1D49C}")]),
        &EmbeddedPdfOptions::default(),
        &mut context,
    )
    .unwrap();
    check_structure(&pdf);
    let body = text(&pdf);
    assert!(body.contains("/FontFile3 ") && body.contains("/Subtype /OpenType"));
    assert!(body.contains("/Subtype /CIDFontType0"));
    assert!(codes(&context).contains(&"W_PDF_FONT_NOT_SUBSET".to_owned()));
}

#[test]
fn styles_inline_html_and_ignores_other_tags() {
    let mut context = Context::pure();
    let document = doc(
        &[],
        vec![Block::Para(vec![
            Inline::Str("E=mc".into()),
            raw_html("<sup>"),
            Inline::Str("2".into()),
            raw_html("</sup>"),
            Inline::Space,
            Inline::Str("H".into()),
            raw_html("<sub>"),
            Inline::Str("2".into()),
            raw_html("</sub>"),
            Inline::Str("O".into()),
            Inline::Space,
            raw_html("<mark>"),
            Inline::Str("marked".into()),
            raw_html("</mark>"),
            raw_html("<br>"),
            raw_html(
                "<span style=\"color: #ff0000; font-weight: bold; text-decoration: line-through\">",
            ),
            Inline::Str("red".into()),
            raw_html("</span>"),
            Inline::Space,
            raw_html("<u>"),
            Inline::Str("under".into()),
            raw_html("</u>"),
            Inline::Space,
            raw_html("<kbd>"),
            Inline::Str("Ctrl".into()),
            raw_html("</kbd>"),
            raw_html("<abbr title=\"x\">"),
            Inline::Str("plain".into()),
            raw_html("</abbr>"),
        ])],
    );
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    check_structure(&pdf);
    let body = text(&pdf);
    assert!(
        body.contains("/F1 7.7 Tf (2) Tj"),
        "a superscript is smaller"
    );
    assert!(body.contains("1 0.95 0.55 rg"), "the mark fill");
    assert!(
        body.contains("BT 1 0 0 rg") && body.contains("/F2 11 Tf (red) Tj"),
        "red bold"
    );
    assert!(
        body.contains("/F5 ") && body.contains("(Ctrl) Tj"),
        "kbd is monospaced"
    );
    assert!(
        body.contains("(plain) Tj"),
        "the text of an ignored tag stays"
    );
    // The line break puts the red text below the first line.
    let positions = text_positions(&pdf);
    assert!(positions.len() >= 2);
    let diagnostics = context.diagnostics();
    assert_eq!(codes(&context), ["W_PDF_RAW_HTML_IGNORED"]);
    assert!(diagnostics[0].message.contains("<abbr>"));
}

#[test]
fn typesets_tex_math_as_vector_formulas() {
    let mut context = Context::pure();
    let document = doc(
        &[],
        vec![
            Block::Para(vec![
                Inline::Str("Ratio".into()),
                Inline::Space,
                math(weavon_ast::MathType::InlineMath, r"\frac{a}{\sqrt{b}}"),
            ]),
            Block::Para(vec![math(
                weavon_ast::MathType::DisplayMath,
                r"\int_0^1 x^2\,dx = \left(\frac{1}{3}\right)",
            )]),
        ],
    );
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    check_structure(&pdf);
    let body = text(&pdf);
    assert_eq!(body.matches("/S /Formula").count(), 2);
    assert!(body.contains(&format!("/Alt {}", utf16_hex(r"\frac{a}{\sqrt{b}}"))));
    assert!(body.contains("/Placement /Inline") && body.contains("/Placement /Block"));
    let content = &content_streams(&pdf)[0];
    assert!(content.contains(" re f"), "the fraction bars");
    assert!(
        content.contains(" m ") && (content.contains(" l ") || content.contains(" c ")),
        "the radical path"
    );
    assert!(content.contains("/Formula <</MCID"));
    assert!(
        !body.contains("frac") || body.contains("/Alt"),
        "no TeX source in the page text"
    );
    assert!(!body.contains("(sqrt"), "no text approximation");
    assert!(context.diagnostics().is_empty(), "{:?}", codes(&context));

    // A formula that does not parse falls back to text with a warning.
    let mut context = Context::pure();
    let broken = doc(
        &[],
        vec![Block::Para(vec![math(
            weavon_ast::MathType::InlineMath,
            r"\frac{a",
        )])],
    );
    let pdf = write_embedded_pdf(&broken, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    check_structure(&pdf);
    assert_eq!(codes(&context), ["W_PDF_MATH_FALLBACK"]);
    assert!(text(&pdf).contains("/F3 "), "the fallback text is italic");
}

#[test]
fn expands_newcommand_macros_from_header_includes_in_math() {
    let header = MetaValue::MetaBlocks(vec![Block::raw_block(
        Format::new("latex"),
        "\\newcommand{\\R}{\\mathbb{R}}\n\\newcommand{\\norm}[1]{\\lVert #1\\rVert}\n\\usepackage{amsmath}\n\\usepackage{minted}".into(),
    )]);
    let document = doc(
        &[("header-includes", header)],
        vec![Block::Para(vec![math(
            weavon_ast::MathType::InlineMath,
            r"\norm{x} \in \R",
        )])],
    );
    let mut context = Context::pure();
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    check_structure(&pdf);
    // The unsupported package warns; the macros expand, so the formula
    // lays out. (The core fonts have no double bar, so `\lVert` warns.)
    let found = codes(&context);
    assert_eq!(found[0], "W_PDF_LATEX_PACKAGE_UNSUPPORTED");
    assert!(
        !found.contains(&"W_PDF_MATH_FALLBACK".to_owned()),
        "{found:?}"
    );
    assert!(context.diagnostics()[0].message.contains("minted"));
    let body = text(&pdf);
    assert!(body.contains("/S /Formula"));
    assert!(
        body.contains("(R) Tj"),
        "the double-struck R as a plain letter"
    );
    // The alt text keeps the source as the author wrote it.
    assert!(body.contains(&utf16_hex(r"\norm{x} \in \R")));
}

const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"50\" viewBox=\"0 0 100 50\">\
<rect x=\"5\" y=\"5\" width=\"90\" height=\"40\" fill=\"#3366cc\"/>\
<text x=\"50\" y=\"30\" text-anchor=\"middle\" font-size=\"12\" fill=\"white\">Hi SVG</text>\
<filter id=\"f\"/></svg>";

#[test]
fn embeds_svg_images_as_vector_forms() {
    let mut context = Context::pure();
    context.media.insert(
        "chart.svg",
        MediaItem {
            mime_type: "image/svg+xml".into(),
            contents: SVG.as_bytes().to_vec(),
        },
    );
    let document = doc(
        &[],
        vec![Block::Para(vec![Inline::image(
            Attr::default(),
            words("A chart"),
            Target::new("chart.svg", ""),
        )])],
    );
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    check_structure(&pdf);
    let body = text(&pdf);
    assert!(
        body.contains(
            "/Type /XObject /Subtype /Form /BBox [0 0 100 50] /Matrix [0.01 0 0 0.02 0 0]"
        )
    );
    assert!(!body.contains("/Subtype /Image"), "no raster image");
    assert!(
        body.contains("(Hi SVG) Tj"),
        "the SVG text uses the embedded fonts"
    );
    assert!(body.contains(" /Im1 Do"));
    assert!(body.contains("/S /Figure") && body.contains(&utf16_hex("A chart")));
    assert_eq!(codes(&context), ["W_SVG_FEATURE_UNSUPPORTED"]);
    assert!(context.diagnostics()[0].message.contains("filter"));
}

#[test]
fn claims_the_requested_standards() {
    let render_with = |standards: Option<Vec<PdfStandard>>, meta: &[(&str, MetaValue)]| {
        let mut context = Context::pure();
        let options = EmbeddedPdfOptions {
            standards,
            ..EmbeddedPdfOptions::default()
        };
        let pdf = write_embedded_pdf(&doc(meta, vec![para("x")]), &options, &mut context).unwrap();
        check_structure(&pdf);
        (text(&pdf), codes(&context))
    };
    let (default, _) = render_with(None, &[]);
    assert!(default.contains("<pdfaid:conformance>U</pdfaid:conformance>"));
    assert!(default.contains("<pdfuaid:part>1</pdfuaid:part>"));
    assert!(
        default.contains("pdfaExtension:schemas"),
        "the pdfuaid extension schema"
    );
    assert!(default.contains("/DestOutputProfile ") && default.contains(" /N 3"));

    let (archive, _) = render_with(Some(vec![PdfStandard::A2b]), &[]);
    assert!(archive.contains("<pdfaid:conformance>B</pdfaid:conformance>"));
    assert!(!archive.contains("<pdfuaid:part>") && !archive.contains("pdfaExtension"));

    let (ua, _) = render_with(Some(vec![PdfStandard::Ua1]), &[]);
    assert!(ua.contains("<pdfuaid:part>1</pdfuaid:part>"));
    assert!(!ua.contains("pdfaid:part") && !ua.contains("/OutputIntents"));

    let list = MetaValue::MetaList(vec![meta_text("a-2b"), meta_text("x-9")]);
    let (from_meta, warnings) = render_with(None, &[("pdf-standard", list)]);
    assert!(from_meta.contains("<pdfaid:conformance>B</pdfaid:conformance>"));
    assert_eq!(warnings, ["W_PDF_STANDARD_UNSUPPORTED"]);

    for none in ["none", "None"] {
        let (plain, warnings) = render_with(None, &[("pdf-standard", meta_text(none))]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(!plain.contains("pdfaid:part") && !plain.contains("<pdfuaid:part>"));
        assert!(!plain.contains("/OutputIntents"));
    }
}

#[test]
fn annotations_print_and_the_trailer_has_an_identifier() {
    let pdf = render(&doc(
        &[],
        vec![Block::Para(vec![link("https://example.org", "site")])],
    ));
    let body = text(&pdf);
    let annots = body.matches("/Subtype /Link").count();
    assert!(annots >= 1);
    assert_eq!(
        body.matches("/Subtype /Link").count(),
        body.matches(" /F 4").count()
    );
    assert!(body.contains("/ID [<"));
    assert!(!body.contains("/Encrypt"));
}

#[test]
fn applies_presets_from_metadata() {
    let blocks = vec![
        header(1, "a", "First"),
        para("One."),
        header(2, "b", "Second"),
        para("Two."),
    ];
    let pdf = render(&doc(&[("pdf-preset", meta_text("slides"))], blocks.clone()));
    check_structure(&pdf);
    assert!(text(&pdf).contains("/MediaBox [0 0 720 405]"));
    assert_eq!(page_count(&pdf), 2, "each slide heading starts a page");

    let pdf = render(&doc(
        &[
            ("pdf-preset", meta_text("report")),
            ("title", meta_text("Annual")),
        ],
        blocks.clone(),
    ));
    let body = text(&pdf);
    assert!(body.contains("/Subtype /Header>> BDC") && body.matches("(Annual) Tj").count() >= 2);

    // An explicit option beats the preset.
    let options = EmbeddedPdfOptions {
        preset: Some(PdfPreset::Book),
        font_size_pt: 12.0,
        ..EmbeddedPdfOptions::default()
    };
    let pdf = write_embedded_pdf(&doc(&[], blocks), &options, &mut Context::pure()).unwrap();
    let body = text(&pdf);
    assert!(body.contains("/MediaBox [0 0 432 648]"));
    assert!(body.contains("/F1 12 Tf"));
}

#[test]
fn applies_css_with_two_columns_headers_and_footers() {
    let css = "@page { size: A4; margin: 54pt } body { columns: 2; font-size: 10pt } h1 { color: #ff0000; font-size: 20pt }";
    let sentence = "Column text flows down the first column and then the second one.";
    let mut blocks = vec![header(1, "t", "Heading")];
    blocks.extend((0..60).map(|_| para(sentence)));
    let options = EmbeddedPdfOptions {
        header_left: Some("{title}".into()),
        footer_right: Some("Page {page} of {pages}".into()),
        ..EmbeddedPdfOptions::default()
    };
    let document = doc(
        &[("pdf-css", meta_text(css)), ("title", meta_text("Columns"))],
        blocks,
    );
    let mut context = Context::pure();
    let pdf = write_embedded_pdf(&document, &options, &mut context).unwrap();
    check_structure(&pdf);
    let body = text(&pdf);
    assert!(body.contains("/MediaBox [0 0 595.28 841.89]"));
    assert!(
        body.contains("1 0 0 rg") && body.contains("/F2 20 Tf"),
        "the h1 rule"
    );
    assert!(body.contains("/F1 10 Tf"), "the body size");
    let streams = content_streams(&pdf);
    assert!(streams[0].contains(" 0 cm\n"), "the second column");
    // Each column offset is inside one marked-content sequence.
    for sequence in streams[0].split("EMC\n") {
        assert_eq!(
            sequence.matches(" 0 cm\n").count(),
            sequence.matches("\nQ\n").count()
        );
    }
    let pages = page_count(&pdf);
    assert!(body.contains(&format!("(Page 1 of {pages}) Tj")));
    assert!(body.contains("(Columns) Tj"));
    for stream in &streams {
        check_marked_content(stream);
    }
    assert!(context.diagnostics().is_empty(), "{:?}", codes(&context));
}

#[test]
fn typesets_supported_raw_latex_and_geometry() {
    let header = MetaValue::MetaBlocks(vec![Block::raw_block(
        Format::new("latex"),
        "\\usepackage[margin=1in,a4paper]{geometry}\\usepackage{hyperref}".into(),
    )]);
    let document = doc(
        &[("header-includes", header)],
        vec![
            Block::raw_block(
                Format::new("latex"),
                "\\noindent\\textbf{Bold} and \\emph{it} and \\texttt{mono}\\vspace{2em}\\clearpage".into(),
            ),
            Block::Para(vec![
                Inline::Str("Inline".into()),
                Inline::Space,
                Inline::raw_inline(Format::new("tex"), "\\textbf{strong}".into()),
            ]),
        ],
    );
    let mut context = Context::pure();
    let pdf = write_embedded_pdf(&document, &EmbeddedPdfOptions::default(), &mut context).unwrap();
    check_structure(&pdf);
    assert!(context.diagnostics().is_empty(), "{:?}", codes(&context));
    let body = text(&pdf);
    assert!(body.contains("/MediaBox [0 0 595.28 841.89]"));
    assert!(body.contains("/F2 11 Tf (Bold) Tj"));
    assert!(body.contains("(it) Tj") && body.contains("/F3 "));
    assert!(body.contains("/F5 11 Tf (mono) Tj"));
    assert!(body.contains("(strong) Tj"));
    assert_eq!(page_count(&pdf), 2, "\\clearpage");
}

/// A host that "compiles" a LaTeX fragment by writing a prepared PDF.
struct FragmentHost {
    files: BTreeMap<Text, Vec<u8>>,
    pdf: Vec<u8>,
    /// The programs that ran and the LaTeX files that were written.
    log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    installed: &'static [&'static str],
}

impl FragmentHost {
    fn new(pdf: Vec<u8>, installed: &'static [&'static str]) -> Self {
        FragmentHost {
            files: BTreeMap::new(),
            pdf,
            log: Default::default(),
            installed,
        }
    }

    fn record(&self, entry: String) {
        if let Ok(mut log) = self.log.lock() {
            log.push(entry);
        }
    }
}

impl Host for FragmentHost {
    fn read_file(&mut self, path: &str) -> std::io::Result<Vec<u8>> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, path.to_owned()))
    }

    fn write_file(&mut self, path: &str, contents: &[u8]) -> std::io::Result<()> {
        self.record(format!(
            "write {path}: {}",
            String::from_utf8_lossy(contents)
        ));
        self.files.insert(path.into(), contents.to_vec());
        Ok(())
    }

    fn create_temporary_directory(
        &mut self,
        parent: &str,
        template: &str,
    ) -> std::io::Result<Text> {
        Ok(format!("{parent}/{template}1").into())
    }

    fn remove_directory(&mut self, path: &str, _recursive: bool) -> std::io::Result<()> {
        self.files.retain(|name, _| !name.starts_with(path));
        Ok(())
    }

    fn run_process_with(&mut self, request: &ProcessRequest<'_>) -> std::io::Result<ProcessOutput> {
        self.record(format!(
            "run {} in {}",
            request.program,
            request.working_directory.unwrap_or("")
        ));
        self.record(format!(
            "args {} env {}",
            request.arguments.join(" "),
            request
                .environment
                .iter()
                .map(|(name, value)| format!("{name}={}", value.as_deref().unwrap_or("")))
                .collect::<Vec<_>>()
                .join(" ")
        ));
        if !self.installed.contains(&request.program) {
            return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "missing"));
        }
        let dir = request.working_directory.unwrap_or(".");
        self.files
            .insert(format!("{dir}/fragment.pdf").into(), self.pdf.clone());
        Ok(ProcessOutput {
            exit_code: 0,
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    }
}

/// A real PDF with one page and text, as an engine writes it.
fn fragment_pdf() -> Vec<u8> {
    let options = EmbeddedPdfOptions {
        page_size: PageSize::Custom {
            width_pt: 200.0,
            height_pt: 100.0,
        },
        margin_pt: 10.0,
        page_numbers: false,
        ..EmbeddedPdfOptions::default()
    };
    let mut context = Context::pure();
    context.set_source_date_epoch(Some(1));
    write_embedded_pdf(
        &doc(&[], vec![para("Tikz drawing")]),
        &options,
        &mut context,
    )
    .unwrap()
}

fn tikz_document(mode: Option<&str>) -> Pandoc {
    let mut meta = Vec::new();
    if let Some(mode) = mode {
        meta.push(("pdf-fallback", meta_text(mode)));
    }
    doc(
        &meta,
        vec![
            para("Before."),
            Block::raw_block(
                Format::new("latex"),
                "\\begin{tikzpicture}\\draw (0,0) -- (1,1);\\end{tikzpicture}".into(),
            ),
            para("After."),
        ],
    )
}

#[test]
fn fragment_fallback_imports_the_compiled_page_as_a_form() {
    let host = FragmentHost::new(fragment_pdf(), &["xelatex"]);
    let mut context = Context::new(Box::new(host)).with_compat(CompatMode::Native);
    context.set_source_date_epoch(Some(1_700_000_000));
    context.set_trusted_pdf_fallback(Some("fragment".into()));
    let pdf = write_embedded_pdf(
        &tikz_document(None),
        &EmbeddedPdfOptions::default(),
        &mut context,
    )
    .unwrap();
    check_structure(&pdf);
    assert!(context.diagnostics().is_empty(), "{:?}", codes(&context));
    let body = text(&pdf);
    assert!(
        body.contains(
            "/Subtype /Form /BBox [0 0 200 100] /Matrix [0.005 0 0 0.01 0 0] /Resources <<"
        )
    );
    // The fragment brings its own font objects.
    assert_eq!(body.matches("/FontFile2 ").count(), 2);
    assert!(
        body.contains("/S /Figure")
            && body.contains(&utf16_hex(
                "\\begin{tikzpicture}\\draw (0,0) -- (1,1);\\end{tikzpicture}"
            ))
    );
    assert!(body.contains("(Before.) Tj") && body.contains("(After.) Tj"));
    // The form draws the text of the fragment page with its own fonts.
    let form = raw_streams(&pdf)
        .into_iter()
        .find(|stream| stream.dict.contains("/Subtype /Form"))
        .expect("the form");
    let content = String::from_utf8(inflate(&pdf[form.data])).unwrap();
    assert!(content.contains("BT ") && (content.contains("> Tj") || content.contains("] TJ")));

    // The reader opens the result.
    let read = weavon_pdf::read_pdf(
        &pdf,
        &weavon_core::ReaderOptions::default(),
        &mut Context::pure(),
    );
    assert!(read.is_ok());

    // With no engine, the block warns and the PDF skips it.
    let host = FragmentHost::new(Vec::new(), &[]);
    let mut context = Context::new(Box::new(host));
    let pdf = write_embedded_pdf(
        &tikz_document(None),
        &EmbeddedPdfOptions {
            fallback: Some(PdfFallbackMode::Fragment),
            ..EmbeddedPdfOptions::default()
        },
        &mut context,
    )
    .unwrap();
    check_structure(&pdf);
    assert_eq!(
        codes(&context),
        ["W_PDF_FRAGMENT_FAILED", "W_PDF_UNSUPPORTED_RAW_LATEX"]
    );
    assert!(
        context.diagnostics()[0]
            .message
            .contains("lualatex is not installed")
    );
}

#[test]
fn fragment_fallback_tries_the_engines_in_order() {
    let host = FragmentHost::new(fragment_pdf(), &["pdflatex"]);
    let log = std::sync::Arc::clone(&host.log);
    let mut context = Context::new(Box::new(host));
    let options = EmbeddedPdfOptions {
        fallback: Some(PdfFallbackMode::Fragment),
        ..EmbeddedPdfOptions::default()
    };
    let header = MetaValue::MetaBlocks(vec![Block::raw_block(
        Format::new("latex"),
        "\\usetikzlibrary{arrows}".into(),
    )]);
    let mut document = tikz_document(None);
    document.meta.0.insert("header-includes".into(), header);
    let pdf = write_embedded_pdf(&document, &options, &mut context).unwrap();
    check_structure(&pdf);
    assert!(context.diagnostics().is_empty(), "{:?}", codes(&context));
    let log = log.lock().unwrap().clone();
    let runs: Vec<&str> = log
        .iter()
        .filter(|entry| entry.starts_with("run "))
        .map(String::as_str)
        .collect();
    assert_eq!(
        runs,
        [
            "run lualatex in /tmp/weavon-fragment1",
            "run xelatex in /tmp/weavon-fragment1",
            "run pdflatex in /tmp/weavon-fragment1"
        ]
    );
    let source = log
        .iter()
        .find(|entry| entry.starts_with("write /tmp/weavon-fragment1/fragment.tex"))
        .expect("the fragment source");
    assert!(source.contains("\\documentclass[preview,border=1pt]{standalone}"));
    assert!(source.contains("\\usepackage{tikz}") && source.contains("\\usetikzlibrary{arrows}"));
    assert!(source.contains("objcompresslevel"), "no object streams");
    let args: Vec<&String> = log
        .iter()
        .filter(|entry| entry.starts_with("args "))
        .collect();
    assert_eq!(args.len(), 3);
    for entry in args {
        assert_eq!(
            entry.as_str(),
            "args -no-shell-escape -interaction=nonstopmode -halt-on-error fragment.tex env openin_any=p openout_any=p shell_escape=f"
        );
    }
}

#[test]
fn document_metadata_never_starts_an_external_engine() {
    for mode in ["fragment", "document"] {
        let host = FragmentHost::new(fragment_pdf(), &["lualatex", "xelatex", "pdflatex"]);
        let log = std::sync::Arc::clone(&host.log);
        let mut context = Context::new(Box::new(host)).with_compat(CompatMode::Native);
        let pdf = write_embedded_pdf(
            &tikz_document(Some(mode)),
            &EmbeddedPdfOptions::default(),
            &mut context,
        )
        .unwrap();
        check_structure(&pdf);
        assert!(
            !log.lock()
                .unwrap()
                .iter()
                .any(|entry| entry.starts_with("run ")),
            "metadata pdf-fallback: {mode} ran a process"
        );
        assert_eq!(
            codes(&context),
            ["W_PDF_FALLBACK_UNTRUSTED", "W_PDF_UNSUPPORTED_RAW_LATEX"]
        );
    }
}

#[test]
fn document_fallback_returns_a_structured_error() {
    let mut context = Context::pure();
    let document_mode = EmbeddedPdfOptions {
        fallback: Some(PdfFallbackMode::Document),
        ..EmbeddedPdfOptions::default()
    };
    let error = write_embedded_pdf(&tikz_document(None), &document_mode, &mut context).unwrap_err();
    assert!(
        error.to_string().contains(PDF_FALLBACK_DOCUMENT_CODE),
        "{error}"
    );
    assert_eq!(codes(&context), ["W_PDF_FALLBACK_DOCUMENT"]);
    // A document that the engine can typeset does not fall back.
    let plain = doc(&[], vec![para("Fine.")]);
    assert!(write_embedded_pdf(&plain, &document_mode, &mut Context::pure()).is_ok());
}
