//! Tests of the PDF reader: the round trip of the embedded engine, untagged
//! layout recovery, cross-reference streams, fonts, scanned pages and
//! hostile input.

#![cfg(test)]

use std::io::Write as _;
use std::time::{Duration, Instant};

use weavon_ast::{
    Attr, Block, Caption, Cell, ColSpec, Inline, ListAttributes, Meta, MetaValue, Pandoc, Row,
    Table, TableBody, TableFoot, TableHead, Target,
};
use weavon_core::{Context, MediaItem, ReaderOptions, Severity};
use weavon_pdf::{
    EmbeddedPdfOptions, PAGE_TRUNCATED_DIAGNOSTIC_CODE, PdfPageFallback, PdfPageInfo,
    SCANNED_PAGE_DIAGNOSTIC_CODE, STRUCTURE_TREE_DIAGNOSTIC_CODE, read_pdf, read_pdf_with_fallback,
    write_embedded_pdf,
};

// Helpers for documents.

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

fn plain_cell(text: &str) -> Cell {
    Cell {
        content: vec![Block::Plain(words(text))],
        ..Cell::default()
    }
}

fn row(cells: &[&str]) -> Row {
    Row {
        attr: Attr::default(),
        cells: cells.iter().map(|text| plain_cell(text)).collect(),
    }
}

/// Returns the plain text of inlines.
fn inline_text(inlines: &[Inline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            Inline::Str(text) => out.push_str(text),
            Inline::Code(b) => {
                let (_, text) = &**b;
                out.push_str(text)
            }
            Inline::Space | Inline::SoftBreak | Inline::LineBreak => out.push(' '),
            Inline::Emph(inner) | Inline::Strong(inner) => {
                out.push_str(&inline_text(inner));
            }
            Inline::Span(b) => {
                let (_, inner) = &**b;
                out.push_str(&inline_text(inner));
            }
            Inline::Link(b) => {
                let (_, inner, _) = &**b;
                out.push_str(&inline_text(inner))
            }
            Inline::Image(b) => {
                let (_, alt, _) = &**b;
                out.push_str(&inline_text(alt))
            }
            _ => {}
        }
    }
    out
}

/// Returns the plain text of blocks, one line for each block.
fn block_text(blocks: &[Block]) -> String {
    let mut out = String::new();
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => {
                out.push_str(&inline_text(inlines));
                out.push('\n');
            }
            Block::Header(b) => {
                let (_, _, inlines) = &**b;
                out.push_str(&inline_text(inlines));
                out.push('\n');
            }
            Block::CodeBlock(b) => {
                let (_, text) = &**b;
                out.push_str(text);
                out.push('\n');
            }
            Block::BlockQuote(inner) => {
                out.push_str(&block_text(inner));
            }
            Block::Div(b) => {
                let (_, inner) = &**b;
                out.push_str(&block_text(inner));
            }
            Block::Figure(b) => {
                let (_, caption, inner) = &**b;
                out.push_str(&block_text(inner));
                out.push_str(&block_text(&caption.long));
            }
            Block::BulletList(items) => {
                for item in items {
                    out.push_str(&block_text(item));
                }
            }
            Block::OrderedList(b) => {
                let (_, items) = &**b;
                for item in items {
                    out.push_str(&block_text(item));
                }
            }
            Block::Table(table) => {
                for row in table
                    .head
                    .rows
                    .iter()
                    .chain(table.bodies.iter().flat_map(|body| &body.body))
                {
                    for cell in &row.cells {
                        out.push_str(&block_text(&cell.content));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn cell_text(cell: &Cell) -> String {
    block_text(&cell.content).trim().to_owned()
}

fn read(bytes: &[u8]) -> (Pandoc, Context) {
    let mut context = Context::pure();
    let doc = read_pdf(bytes, &ReaderOptions::default(), &mut context).unwrap();
    (doc, context)
}

fn read_error(bytes: &[u8]) -> String {
    let mut context = Context::pure();
    match read_pdf(bytes, &ReaderOptions::default(), &mut context) {
        Ok(doc) => panic!("expected an error, got {doc:?}"),
        Err(error) => format!("{error:?}"),
    }
}

// Helpers for PDF files.

fn zlib(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

/// Returns a stream object body.
fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// Builds a PDF file with a classic cross-reference table. Object `n` has
/// the body `objects[n - 1]`.
fn classic_pdf(objects: &[Vec<u8>], trailer: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n", index + 1).bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let start = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} {trailer} >>\nstartxref\n{start}\n%%EOF\n",
            objects.len() + 1
        )
        .bytes(),
    );
    out
}

/// A one-page document with the given content stream and font resources.
fn page_pdf(content: &[u8], extra_resources: &str, extra_objects: &[Vec<u8>]) -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R /F2 6 0 R >> {extra_resources} >> /Contents 4 0 R >>"
        )
        .into_bytes(),
        stream("/Filter /FlateDecode", &zlib(content)),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>"
            .to_vec(),
    ];
    objects.extend_from_slice(extra_objects);
    classic_pdf(&objects, "/Root 1 0 R")
}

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

/// A 2 by 2 RGB PNG file.
fn tiny_png() -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = 2u32.to_be_bytes().to_vec();
    header.extend(2u32.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    out.extend(png_chunk(b"IHDR", &header));
    let rows = [0, 255, 0, 0, 0, 255, 0, 0, 0, 0, 255, 255, 255, 255];
    out.extend(png_chunk(b"IDAT", &zlib(&rows)));
    out.extend(png_chunk(b"IEND", b""));
    out
}

// The round trip of the embedded engine.

fn rich_document() -> Pandoc {
    let mut meta = Meta::default();
    meta.0.insert(
        "title".into(),
        MetaValue::MetaInlines(words("Round Trip Report")),
    );
    meta.0.insert(
        "author".into(),
        MetaValue::MetaList(vec![MetaValue::MetaInlines(words("Ada Lovelace"))]),
    );
    let mut paragraph = words("This has");
    paragraph.extend([
        Inline::Space,
        Inline::Emph(words("emphasised words")),
        Inline::Space,
        Inline::Str("and".into()),
        Inline::Space,
        Inline::Strong(words("strong words")),
        Inline::Space,
        Inline::Str("with".into()),
        Inline::Space,
        Inline::code(Attr::default(), "inline_code".into()),
        Inline::Space,
        Inline::Str("inside.".into()),
    ]);
    let table = Table {
        attr: Attr::default(),
        caption: Caption::default(),
        col_specs: vec![ColSpec::default(); 2],
        head: TableHead {
            attr: Attr::default(),
            rows: vec![row(&["Name", "Value"])],
        },
        bodies: vec![TableBody {
            body: vec![row(&["Alpha", "10"]), row(&["Beta", "20"])],
            ..TableBody::default()
        }],
        foot: TableFoot::default(),
    };
    Pandoc {
        meta,
        blocks: vec![
            Block::header(1, Attr::new("intro", vec![], vec![]), words("Introduction")),
            Block::Para(paragraph),
            Block::header(2, Attr::new("details", vec![], vec![]), words("Details")),
            Block::BulletList(vec![
                vec![Block::Plain(words("First item"))],
                vec![Block::Plain(words("Second item"))],
            ]),
            Block::ordered_list(
                ListAttributes::default(),
                vec![
                    vec![Block::Plain(words("Step one"))],
                    vec![Block::Plain(words("Step two"))],
                ],
            ),
            Block::Table(Box::new(table)),
            Block::BlockQuote(vec![Block::Para(words("Quoted wisdom stays here."))]),
            Block::code_block(
                Attr::default(),
                "fn main() {\n    println!(\"hi\");\n}".into(),
            ),
            Block::Para(vec![Inline::image(
                Attr::default(),
                words("A tiny square"),
                Target::new("square.png", ""),
            )]),
            Block::Para(words("The final paragraph.")),
        ],
    }
}

fn find_block<'a>(blocks: &'a [Block], test: &dyn Fn(&Block) -> bool) -> Option<&'a Block> {
    for block in blocks {
        if test(block) {
            return Some(block);
        }
        let inner: Option<&[Block]> = match block {
            Block::BlockQuote(inner) => Some(inner),
            Block::Div(b) => {
                let (_, inner) = &**b;
                Some(inner)
            }
            Block::Figure(b) => {
                let (_, _, inner) = &**b;
                Some(inner)
            }
            _ => None,
        };
        if let Some(found) = inner.and_then(|inner| find_block(inner, test)) {
            return Some(found);
        }
    }
    None
}

fn has_inline(inlines: &[Inline], test: &dyn Fn(&Inline) -> bool) -> bool {
    inlines.iter().any(|inline| {
        test(inline)
            || match inline {
                Inline::Emph(inner) | Inline::Strong(inner) => has_inline(inner, test),
                Inline::Span(b) => {
                    let (_, inner) = &**b;
                    has_inline(inner, test)
                }
                _ => false,
            }
    })
}

#[test]
fn embedded_pdf_round_trip_keeps_structure() {
    let mut context = Context::pure();
    context.set_source_date_epoch(Some(1_700_000_000));
    context.media.insert(
        "square.png",
        MediaItem {
            mime_type: "image/png".into(),
            contents: tiny_png(),
        },
    );
    let pdf = write_embedded_pdf(
        &rich_document(),
        &EmbeddedPdfOptions::default(),
        &mut context,
    )
    .unwrap();
    let (doc, context) = read(&pdf);
    assert!(
        context.diagnostics().is_empty(),
        "{:?}",
        context.diagnostics()
    );

    assert_eq!(
        doc.meta.0.get("title"),
        Some(&MetaValue::MetaInlines(words("Round Trip Report")))
    );
    assert_eq!(
        doc.meta.0.get("author"),
        Some(&MetaValue::MetaList(vec![MetaValue::MetaInlines(words(
            "Ada Lovelace"
        ))]))
    );

    let blocks = &doc.blocks;
    // The title block on the page repeats the metadata, so it goes.
    assert_eq!(
        blocks[0],
        Block::header(1, Attr::default(), words("Introduction")),
        "{blocks:#?}"
    );
    assert!(blocks.contains(&Block::header(2, Attr::default(), words("Details"))));

    let Some(Block::Para(paragraph)) = find_block(
        blocks,
        &|block| matches!(block, Block::Para(inlines) if inline_text(inlines).starts_with("This has")),
    ) else {
        panic!("no styled paragraph in {blocks:#?}");
    };
    assert_eq!(
        inline_text(paragraph),
        "This has emphasised words and strong words with inline_code inside."
    );
    assert!(has_inline(paragraph, &|inline| *inline
        == Inline::Emph(words("emphasised words"))));
    assert!(has_inline(paragraph, &|inline| *inline
        == Inline::Strong(words("strong words"))));
    assert!(has_inline(
        paragraph,
        &|inline| matches!(inline, Inline::Code(b) if (&b.1) == "inline_code")
    ));

    assert!(
        blocks.contains(&Block::BulletList(vec![
            vec![Block::Plain(words("First item"))],
            vec![Block::Plain(words("Second item"))],
        ])),
        "{blocks:#?}"
    );
    let Some(Block::OrderedList(b)) =
        find_block(blocks, &|block| matches!(block, Block::OrderedList(..)))
    else {
        panic!("no ordered list in {blocks:#?}");
    };
    let (attributes, items) = &**b;
    assert_eq!(attributes.start, 1);
    assert_eq!(
        items,
        &vec![
            vec![Block::Plain(words("Step one"))],
            vec![Block::Plain(words("Step two"))],
        ]
    );

    let Some(Block::Table(table)) = find_block(blocks, &|block| matches!(block, Block::Table(_)))
    else {
        panic!("no table in {blocks:#?}");
    };
    let head: Vec<String> = table.head.rows[0].cells.iter().map(cell_text).collect();
    assert_eq!(head, ["Name", "Value"]);
    let body: Vec<Vec<String>> = table.bodies[0]
        .body
        .iter()
        .map(|row| row.cells.iter().map(cell_text).collect())
        .collect();
    assert_eq!(body, [["Alpha", "10"], ["Beta", "20"]]);
    assert_eq!(table.col_specs.len(), 2);

    assert!(blocks.contains(&Block::BlockQuote(vec![Block::Para(words(
        "Quoted wisdom stays here."
    ))])));
    assert!(
        blocks.contains(&Block::code_block(
            Attr::default(),
            "fn main() {\n    println!(\"hi\");\n}".into()
        )),
        "{blocks:#?}"
    );
    let Some(Block::Para(figure)) = find_block(
        blocks,
        &|block| matches!(block, Block::Para(inlines) if inlines.iter().any(|inline| matches!(inline, Inline::Image(..)))),
    ) else {
        panic!("no figure in {blocks:#?}");
    };
    assert!(matches!(&figure[..], [Inline::Image(b)] if b.1 == words("A tiny square")));
    assert_eq!(
        blocks.last(),
        Some(&Block::Para(words("The final paragraph.")))
    );
    // Page numbers are artifacts.
    assert!(!block_text(blocks).lines().any(|line| line.trim() == "1"));
}

// Untagged layout recovery.

#[test]
fn untagged_pdf_recovers_headings_paragraphs_lists_and_tables() {
    let content = b"BT /F1 24 Tf 72 720 Td (Annual Report) Tj ET\n\
        BT /F1 12 Tf 72 690 Td (This is the first paragraph of body text that) Tj ET\n\
        BT /F1 12 Tf 72 676 Td (continues on a second line.) Tj ET\n\
        BT /F1 12 Tf 72 650 Td (A second paragraph starts after a gap.) Tj ET\n\
        BT /F1 12 Tf 72 624 Td (\\225 Apples) Tj ET\n\
        BT /F1 12 Tf 72 610 Td (\\225 Pears) Tj ET\n\
        BT /F2 12 Tf 72 584 Td (Fruit) Tj ET BT /F2 12 Tf 250 584 Td (Price) Tj ET\n\
        BT /F1 12 Tf 72 570 Td (Apple) Tj ET BT /F1 12 Tf 250 570 Td (1.20) Tj ET\n\
        BT /F1 12 Tf 72 556 Td (Pear) Tj ET BT /F1 12 Tf 250 556 Td (0.90) Tj ET\n\
        BT /F1 17 Tf 72 520 Td (Summary) Tj ET\n\
        BT /F1 12 Tf 72 500 Td [(Kerned) -40 ( text)] TJ ET\n\
        BT /F1 12 Tf 72 486 Td (1. First step) Tj 0 -14 Td (2. Second step) Tj ET\n";
    let (doc, context) = read(&page_pdf(content, "", &[]));
    assert!(context.diagnostics().is_empty());
    let blocks = doc.blocks;
    assert_eq!(
        blocks[0],
        Block::header(1, Attr::default(), words("Annual Report"))
    );
    assert_eq!(
        blocks[1],
        Block::Para(words(
            "This is the first paragraph of body text that continues on a second line."
        ))
    );
    assert_eq!(
        blocks[2],
        Block::Para(words("A second paragraph starts after a gap."))
    );
    assert_eq!(
        blocks[3],
        Block::BulletList(vec![
            vec![Block::Plain(words("Apples"))],
            vec![Block::Plain(words("Pears"))],
        ])
    );
    let Block::Table(table) = &blocks[4] else {
        panic!("no table in {blocks:#?}");
    };
    let head: Vec<String> = table.head.rows[0].cells.iter().map(cell_text).collect();
    assert_eq!(head, ["Fruit", "Price"]);
    let body: Vec<Vec<String>> = table.bodies[0]
        .body
        .iter()
        .map(|row| row.cells.iter().map(cell_text).collect())
        .collect();
    assert_eq!(body, [["Apple", "1.20"], ["Pear", "0.90"]]);
    assert_eq!(
        blocks[5],
        Block::header(2, Attr::default(), words("Summary"))
    );
    assert_eq!(blocks[6], Block::Para(words("Kerned text")));
    let Block::OrderedList(bx) = &blocks[7] else {
        panic!("no ordered list in {blocks:#?}");
    };
    let (attributes, items) = &**bx;
    assert_eq!(attributes.start, 1);
    assert_eq!(
        items,
        &vec![
            vec![Block::Plain(words("First step"))],
            vec![Block::Plain(words("Second step"))],
        ]
    );
    assert_eq!(blocks.len(), 8);
}

// Cross-reference streams, object streams and fonts.

/// Applies the PNG Up filter to rows of `width` bytes.
fn png_up(data: &[u8], width: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut previous = vec![0u8; width];
    for row in data.chunks(width) {
        out.push(2);
        for (index, &byte) in row.iter().enumerate() {
            out.push(byte.wrapping_sub(previous[index]));
        }
        previous = row.to_vec();
    }
    out
}

#[test]
fn reads_xref_streams_object_streams_to_unicode_and_differences() {
    let to_unicode = b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
        1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
        3 beginbfchar <0001> <03B1> <0003> <D83DDE00> <0004> <00660069> endbfchar\n\
        1 beginbfrange <0002> <0002> [<00E9>] endbfrange\n\
        1 beginbfrange <0010> <0012> <03B2> endbfrange\n\
        endcmap CMapName currentdict /CMap defineresource pop end end";
    let content = b"BT /F1 12 Tf 72 700 Td <00010002000300040010001100 12> Tj ET\n\
        BT /F2 12 Tf 72 670 Td (AB\\200) Tj ET\n";
    // The objects in the object stream: 1, 2, 3, 4, 5 and 7.
    let packed: [(u32, &str); 6] = [
        (1, "<< /Type /Catalog /Pages 2 0 R >>"),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R /F2 5 0 R >> >> /Contents 6 0 R >>",
        ),
        (
            4,
            "<< /Type /Font /Subtype /Type0 /BaseFont /ABCDEF+NotoSans /Encoding /Identity-H /DescendantFonts [7 0 R] /ToUnicode 8 0 R >>",
        ),
        (
            5,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding << /Type /Encoding /BaseEncoding /WinAnsiEncoding /Differences [65 /emdash /Euro 128 /quotedblleft] >> >>",
        ),
        (
            7,
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /ABCDEF+NotoSans /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /W [1 [500 500 500 500] 16 18 500] /DW 1000 >>",
        ),
    ];
    let mut header = String::new();
    let mut body = String::new();
    for (id, text) in packed {
        header.push_str(&format!("{id} {} ", body.len()));
        body.push_str(text);
        body.push('\n');
    }
    let first = header.len();
    let object_stream = format!("{header}{body}");

    // A wrong index in the cross-reference stream finds the object
    // through the object number index of the object stream.
    for shift in [0u16, 100] {
        let mut out = b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = std::collections::BTreeMap::new();
        let mut add = |out: &mut Vec<u8>, id: u32, body: Vec<u8>| {
            offsets.insert(id, out.len());
            out.extend(format!("{id} 0 obj\n").bytes());
            out.extend(body);
            out.extend_from_slice(b"\nendobj\n");
        };
        add(&mut out, 6, stream("/Filter /FlateDecode", &zlib(content)));
        add(
            &mut out,
            8,
            stream("/Filter /ASCIIHexDecode", hex(to_unicode).as_bytes()),
        );
        add(
            &mut out,
            9,
            stream(
                &format!("/Type /ObjStm /N 6 /First {first} /Filter /FlateDecode"),
                &zlib(object_stream.as_bytes()),
            ),
        );
        let xref_offset = out.len();
        offsets.insert(10, xref_offset);
        // Rows of /W [1 4 2]: the type, the offset or stream, the index.
        let mut rows = Vec::new();
        let packed_index = |id: u32| [1u32, 2, 3, 4, 5, 7].iter().position(|&p| p == id);
        for id in 0..=10u32 {
            let (kind, second, third): (u8, u32, u16) = if id == 0 {
                (0, 0, 65535)
            } else if let Some(index) = packed_index(id) {
                (2, 9, index as u16 + shift)
            } else {
                (1, offsets[&id] as u32, 0)
            };
            rows.push(kind);
            rows.extend(second.to_be_bytes());
            rows.extend(third.to_be_bytes());
        }
        let xref_data = zlib(&png_up(&rows, 7));
        out.extend(b"10 0 obj\n");
        out.extend(stream(
            "/Type /XRef /Size 11 /W [1 4 2] /Root 1 0 R /Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 7 >>",
            &xref_data,
        ));
        out.extend(format!("\nendobj\nstartxref\n{xref_offset}\n%%EOF\n").bytes());

        let (doc, context) = read(&out);
        assert!(context.diagnostics().is_empty());
        assert_eq!(
            doc.blocks,
            vec![
                Block::Para(vec![Inline::Str(
                    "\u{3B1}\u{E9}\u{1F600}fi\u{3B2}\u{3B3}\u{3B4}".into()
                )]),
                Block::Para(vec![Inline::Str("\u{2014}\u{20AC}\u{201C}".into())]),
            ]
        );
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out: String = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
    out.push('>');
    out
}

// Scanned pages.

fn scanned_pdf() -> Vec<u8> {
    let content = b"q 612 0 0 792 0 0 cm /Im1 Do Q\n";
    page_pdf(
        content,
        "/XObject << /Im1 7 0 R >>",
        &[stream(
            "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &[128],
        )],
    )
}

struct MockOcr {
    pages: Vec<PdfPageInfo>,
}

impl PdfPageFallback for MockOcr {
    fn extract_page(&mut self, page: &PdfPageInfo) -> Option<Vec<Block>> {
        self.pages.push(page.clone());
        Some(vec![Block::Para(words("Recognised text"))])
    }
}

#[test]
fn scanned_page_without_fallback_warns() {
    let (doc, context) = read(&scanned_pdf());
    assert!(doc.blocks.is_empty());
    let diagnostics = context.diagnostics();
    assert_eq!(diagnostics.len(), 1);
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic.code, SCANNED_PAGE_DIAGNOSTIC_CODE);
    assert_eq!(diagnostic.code, "W_PDF_SCANNED_PAGE_NEEDS_OCR");
    assert_eq!(diagnostic.severity, Severity::Warning);
    assert!(diagnostic.message.contains("ScannedPageNeedsOcr"));
    assert!(diagnostic.message.contains("page 1"));
    assert!(diagnostic.help.is_some());
}

#[test]
fn scanned_page_uses_the_fallback_hook() {
    let mut hook = MockOcr { pages: Vec::new() };
    let mut context = Context::pure();
    let doc = read_pdf_with_fallback(
        &scanned_pdf(),
        &ReaderOptions::default(),
        &mut context,
        Some(&mut hook),
    )
    .unwrap();
    assert_eq!(doc.blocks, vec![Block::Para(words("Recognised text"))]);
    assert!(context.diagnostics().is_empty());
    assert_eq!(
        hook.pages,
        vec![PdfPageInfo {
            page_number: 1,
            width_pt: 612.0,
            height_pt: 792.0,
            image_count: 1,
            text_chars: 0,
        }]
    );
}

// Hostile input.

#[test]
fn rejects_input_that_is_not_pdf() {
    assert!(read_error(b"hello world").contains("not a PDF file"));
}

#[test]
fn rejects_encrypted_files() {
    let pdf = classic_pdf(
        &[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [] /Count 0 >>".to_vec(),
            b"<< /Filter /Standard /V 1 /R 2 /O (x) /U (y) /P -4 >>".to_vec(),
        ],
        "/Root 1 0 R /Encrypt 3 0 R",
    );
    assert!(read_error(&pdf).contains("encrypted PDF files are not supported"));
}

#[test]
fn rejects_a_cyclic_prev_chain() {
    let mut pdf = classic_pdf(
        &[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [] /Count 0 >>".to_vec(),
        ],
        "/Root 1 0 R /Prev 0000000000",
    );
    // Point /Prev at the table itself. The new value has the same length,
    // so the offsets stay valid.
    let start = pdf.windows(10).rposition(|w| w == b"startxref\n").unwrap() + 10;
    let end = start + pdf[start..].iter().position(|&b| b == b'\n').unwrap();
    let offset = String::from_utf8(pdf[start..end].to_vec()).unwrap();
    let at = pdf
        .windows(16)
        .position(|w| w == b"/Prev 0000000000")
        .unwrap();
    pdf[at + 6..at + 16].copy_from_slice(format!("{offset:0>10}").as_bytes());
    assert!(read_error(&pdf).contains("cycle"));
}

#[test]
fn rejects_a_cyclic_page_tree() {
    let pdf = classic_pdf(
        &[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Pages /Kids [2 0 R] /Count 1 >>".to_vec(),
        ],
        "/Root 1 0 R",
    );
    assert!(read_error(&pdf).contains("/Pages tree has a cycle"));
}

#[test]
fn ignores_a_cyclic_structure_tree() {
    let content = b"/P <</MCID 0>> BDC BT /F1 12 Tf 72 700 Td (Hello cycle) Tj ET EMC\n";
    // Element 7 has itself as a kid.
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 6 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R /StructParents 0 >>".to_vec(),
        stream("", content),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /StructTreeRoot /K 7 0 R >>".to_vec(),
        b"<< /Type /StructElem /S /P /K [0 7 0 R] /Pg 3 0 R >>".to_vec(),
    ];
    let (doc, context) = read(&classic_pdf(&objects, "/Root 1 0 R"));
    assert_eq!(doc.blocks, vec![Block::Para(words("Hello cycle"))]);
    assert_eq!(context.diagnostics().len(), 1);
    assert_eq!(
        context.diagnostics()[0].code,
        STRUCTURE_TREE_DIAGNOSTIC_CODE
    );
}

#[test]
fn a_repeated_marked_content_reference_gives_its_text_once() {
    let content = b"/P <</MCID 0>> BDC BT /F1 12 Tf 72 700 Td (Only once) Tj ET EMC\n";
    let kids = "0 ".repeat(200_000);
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 6 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream("", content),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /StructTreeRoot /K 7 0 R >>".to_vec(),
        format!("<< /Type /StructElem /S /P /Pg 3 0 R /K [{kids}] >>").into_bytes(),
    ];
    let (doc, context) = read(&classic_pdf(&objects, "/Root 1 0 R"));
    assert!(context.diagnostics().is_empty());
    assert_eq!(doc.blocks, vec![Block::Para(words("Only once"))]);
}

#[test]
fn stops_a_cyclic_form_xobject() {
    let content = b"/Fm1 Do\n";
    let form = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> /XObject << /Fm1 7 0 R >> >>",
        b"BT /F1 12 Tf 72 700 Td (Inside form) Tj ET /Fm1 Do",
    );
    let pdf = page_pdf(content, "/XObject << /Fm1 7 0 R >>", &[form]);
    let (doc, _) = read(&pdf);
    assert_eq!(doc.blocks, vec![Block::Para(words("Inside form"))]);
}

#[test]
fn rejects_a_flate_bomb_without_large_memory() {
    let bomb = zlib(&vec![b' '; 40 << 20]);
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_vec(),
        stream("/Filter /FlateDecode", &bomb),
    ];
    let error = read_error(&classic_pdf(&objects, "/Root 1 0 R"));
    assert!(error.contains("decodes to more than"), "{error}");
}

#[test]
fn rejects_deeply_nested_objects() {
    let deep = format!(
        "<< /Type /Catalog /Pages 2 0 R /Deep {}1{} >>",
        "[".repeat(5000),
        "]".repeat(5000)
    );
    let objects = vec![
        deep.into_bytes(),
        b"<< /Type /Pages /Kids [] /Count 0 >>".to_vec(),
    ];
    let error = read_error(&classic_pdf(&objects, "/Root 1 0 R"));
    assert!(error.contains("nest deeper"), "{error}");
}

#[test]
fn malformed_and_truncated_input_never_panics() {
    let mut context = Context::pure();
    context.set_source_date_epoch(Some(1_700_000_000));
    let pdf = write_embedded_pdf(
        &rich_document(),
        &EmbeddedPdfOptions::default(),
        &mut context,
    )
    .unwrap();
    let options = ReaderOptions::default();
    let step = (pdf.len() / 97).max(1);
    for end in (0..pdf.len()).step_by(step) {
        let _ = read_pdf(&pdf[..end], &options, &mut Context::pure());
    }
    // Flip bytes with a fixed pseudo-random sequence.
    let mut seed = 0x2545_F491u32;
    for _ in 0..150 {
        let mut copy = pdf.clone();
        for _ in 0..8 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let index = seed as usize % copy.len();
            copy[index] = (seed >> 24) as u8;
        }
        let _ = read_pdf(&copy, &options, &mut Context::pure());
    }
    // Damaged structure: the cross-reference offsets point nowhere, but
    // the reader scans the file for objects.
    let content = b"BT /F1 12 Tf 72 700 Td (Recovered text) Tj ET\n";
    let mut damaged = page_pdf(content, "", &[]);
    let start = damaged
        .windows(4)
        .position(|window| window == b"xref")
        .unwrap();
    damaged.truncate(start);
    damaged.extend(b"trailer\n<< /Root 1 0 R >>\nstartxref\n999999\n%%EOF\n");
    let (doc, _) = read(&damaged);
    assert_eq!(doc.blocks, vec![Block::Para(words("Recovered text"))]);
}

// Work limits for hostile input. Each test builds the repro pattern of
// one review finding and checks that the reader stops fast. The reader
// sets no deadline in these tests, the same as the C ABI, Python, WASM
// and Node surfaces.

/// Reads `bytes` and returns the result and the time it took.
fn timed_read(bytes: &[u8], context: &mut Context) -> (weavon_core::Result<Pandoc>, Duration) {
    let start = Instant::now();
    let result = read_pdf(bytes, &ReaderOptions::default(), context);
    (result, start.elapsed())
}

/// Checks that `elapsed` stays within `limit`, with headroom for
/// unoptimized debug builds running in parallel on shared CI runners.
fn assert_within(elapsed: Duration, limit: Duration) {
    let budget = if cfg!(debug_assertions) {
        limit.saturating_mul(6).max(Duration::from_secs(3))
    } else {
        limit
    };
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(elapsed < budget, "{elapsed:?} (limit {budget:?})");
    }
}

fn has_code(context: &Context, code: &str) -> bool {
    context
        .diagnostics()
        .iter()
        .any(|diagnostic| diagnostic.code == code)
}

/// A document with the given pages. Each page is a content stream; all
/// pages share the font `F1` and the form `X`, object 4.
fn pages_pdf(contents: &[Vec<u8>], form: &[u8]) -> Vec<u8> {
    let count = contents.len();
    let kids: Vec<String> = (0..count)
        .map(|index| format!("{} 0 R", 5 + 2 * index))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {count} /Resources << /Font << /F1 3 0 R >> /XObject << /X 4 0 R >> >> /MediaBox [0 0 612 792] >>",
            kids.join(" ")
        )
        .into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >>",
            form,
        ),
    ];
    for (index, content) in contents.iter().enumerate() {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>",
                6 + 2 * index
            )
            .into_bytes(),
        );
        objects.push(stream("", content));
    }
    classic_pdf(&objects, "/Root 1 0 R")
}

#[test]
fn c1_inherited_resources_are_shared_across_many_kids() {
    // One /Pages node with a 20 KB inline /Resources and 50,000 kids that
    // are missing objects. Each kid used to copy the /Resources.
    let names = "/PDF ".repeat(4000);
    let kids = (0..50_000)
        .map(|id| format!("{} 0 R", 1000 + id))
        .collect::<Vec<_>>()
        .join(" ");
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Resources << /ProcSet [{names}] >> /Kids [{kids}] /Count 50000 >>"
        )
        .into_bytes(),
    ];
    let (result, elapsed) = timed_read(&classic_pdf(&objects, "/Root 1 0 R"), &mut Context::pure());
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(result.unwrap().blocks.is_empty());
    }
    assert_within(elapsed, Duration::from_secs(2));

    // A node with more kids than the node limit stops before its kids go
    // on the stack.
    let kids = "9 0 R ".repeat(100_001);
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{kids}] /Count 1 >>").into_bytes(),
    ];
    let error = read_error(&classic_pdf(&objects, "/Root 1 0 R"));
    assert!(error.contains("more than 100000 nodes"), "{error}");
}

#[test]
fn c2_form_replay_stops_at_the_document_text_budget() {
    // One page runs form X 20,000 times. The form shows a 10 KB string.
    let text = "w".repeat(10_000);
    let form = format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET");
    let content = b"/X Do\n".repeat(20_000);
    let mut context = Context::pure();
    let (result, elapsed) = timed_read(&pages_pdf(&[content], form.as_bytes()), &mut context);
    let doc = result.unwrap();
    assert_within(elapsed, Duration::from_secs(3));
    assert!(has_code(&context, PAGE_TRUNCATED_DIAGNOSTIC_CODE));
    let kept = block_text(&doc.blocks).len();
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(kept > 0 && kept < 4 << 20, "{kept}");
    }

    // Many pages that each run the form: the budget is for the document,
    // so the reader stops and skips the pages after the limit.
    let pages = vec![b"/X Do\n".repeat(100); 300];
    let mut context = Context::pure();
    let (result, elapsed) = timed_read(&pages_pdf(&pages, form.as_bytes()), &mut context);
    let doc = result.unwrap();
    assert_within(elapsed, Duration::from_secs(3));
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(block_text(&doc.blocks).len() < 4 << 20);
    }
    let skipped = context
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code == PAGE_TRUNCATED_DIAGNOSTIC_CODE)
        .unwrap();
    assert!(skipped.message.contains("skips the"), "{}", skipped.message);
}

#[test]
fn c2_form_runs_have_a_document_limit() {
    // Each form run shows no text, so only the form run count stops it.
    let pages = vec![b"/X Do\n".repeat(10_000); 10];
    let mut context = Context::pure();
    let (result, elapsed) = timed_read(&pages_pdf(&pages, b"q Q"), &mut context);
    result.unwrap();
    assert_within(elapsed, Duration::from_secs(3));
    assert!(has_code(&context, PAGE_TRUNCATED_DIAGNOSTIC_CODE));
}

#[test]
fn h1_a_shared_alt_string_counts_for_each_reference() {
    // 20,000 /Figure elements refer to one 20 KB /Alt string.
    let alt = format!("({})", "a".repeat(20_000));
    let kids = (0..20_000)
        .map(|_| "<< /S /Figure /Alt 6 0 R >>")
        .collect::<Vec<_>>()
        .join(" ");
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>".to_vec(),
        stream("", b""),
        format!("<< /Type /StructTreeRoot /K << /S /Document /K [{kids}] >> >>").into_bytes(),
        alt.into_bytes(),
    ];
    let mut context = Context::pure();
    let (result, elapsed) = timed_read(&classic_pdf(&objects, "/Root 1 0 R"), &mut context);
    let doc = result.unwrap();
    assert_within(elapsed, Duration::from_secs(2));
    assert!(has_code(&context, PAGE_TRUNCATED_DIAGNOSTIC_CODE));
    let kept = block_text(&doc.blocks).len();
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(kept > 20_000 && kept < 4 << 20, "{kept}");
    }
}

#[test]
fn h2_h3_repeated_cmap_and_width_ranges_stop_fast() {
    let mut cmap =
        b"begincmap 1 begincodespacerange <0000> <FFFF> endcodespacerange 200 beginbfrange "
            .to_vec();
    for _ in 0..200 {
        cmap.extend_from_slice(b"<0000> <FFFE> <0041> ");
    }
    cmap.extend_from_slice(b"endbfrange endcmap");
    let widths = "0 65534 500 ".repeat(200);
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream("", b"BT /F1 12 Tf 72 700 Td <0000> Tj ET"),
        b"<< /Type /Font /Subtype /Type0 /BaseFont /X /Encoding /Identity-H /DescendantFonts [6 0 R] /ToUnicode 7 0 R >>".to_vec(),
        format!("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /X /W [{widths}] >>").into_bytes(),
        stream("", &cmap),
    ];
    let (result, elapsed) = timed_read(&classic_pdf(&objects, "/Root 1 0 R"), &mut Context::pure());
    let doc = result.unwrap();
    assert_within(elapsed, Duration::from_secs(1));
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert_eq!(block_text(&doc.blocks).trim(), "A");
    }
}

#[test]
fn h4_a_refused_table_is_scanned_once() {
    // 20,000 aligned two-column lines, and a cell budget of 1,000 cells.
    // Each line used to start a new scan to the end of the page.
    let mut content = b"BT /F1 1 Tf 1 TL 72 30000 Td ".to_vec();
    for _ in 0..20_000 {
        content.extend_from_slice(b"[(a)-22800(b)]TJ T* ");
    }
    content.extend_from_slice(b"ET");
    let mut context = Context::pure();
    context.limits.max_table_cells = 1000;
    let (result, elapsed) = timed_read(&page_pdf(&content, "", &[]), &mut context);
    let doc = result.unwrap();
    assert_within(elapsed, Duration::from_secs(3));
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(!doc.blocks.is_empty());
    }
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(
            !doc.blocks
                .iter()
                .any(|block| matches!(block, Block::Table(_)))
        );
    }
}

#[test]
fn h7_recovery_scans_each_byte_once() {
    // `trailer(` without `)`: each trailer used to parse a string to the
    // end of the file.
    let mut pdf = b"%PDF-1.4\n".to_vec();
    while pdf.len() < 100_000 {
        pdf.extend_from_slice(b"trailer(");
    }
    let (result, elapsed) = timed_read(&pdf, &mut Context::pure());
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(result.is_err());
    }
    assert_within(elapsed, Duration::from_millis(100));

    // A trailer dictionary with a string that does not end.
    let mut pdf = b"%PDF-1.4\n".to_vec();
    while pdf.len() < 100_000 {
        pdf.extend_from_slice(b"trailer<</A(");
    }
    let (result, elapsed) = timed_read(&pdf, &mut Context::pure());
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(result.is_err());
    }
    assert_within(elapsed, Duration::from_millis(100));

    // Objects with strings that do not end: each object parse used to
    // read to the end of the file.
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut id = 1;
    while pdf.len() < 100_000 {
        pdf.extend(format!("{id} 0 obj(").bytes());
        id += 1;
    }
    let (result, elapsed) = timed_read(&pdf, &mut Context::pure());
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(result.is_err());
    }
    assert_within(elapsed, Duration::from_millis(500));
}

#[test]
fn h7_comment_after_trailer_scans_each_byte_once() {
    // `trailer%` without a line end: each comment used to run to the end
    // of the file, and the next scan started before it.
    let mut pdf = b"%PDF-1.4\n".to_vec();
    while pdf.len() < 100_000 {
        pdf.extend_from_slice(b"trailer%");
    }
    let (result, elapsed) = timed_read(&pdf, &mut Context::pure());
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(result.is_err());
    }
    assert_within(elapsed, Duration::from_millis(100));
}

#[test]
fn c1_h1_long_names_are_shared() {
    // A 50 KB name as the inherited /Resources and /MediaBox of 20,000
    // kids that are missing objects. Each kid used to copy the name.
    let name = format!("/{}", "N".repeat(50_000));
    let kids = (0..20_000)
        .map(|id| format!("{} 0 R", 1000 + id))
        .collect::<Vec<_>>()
        .join(" ");
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Resources {name} /MediaBox {name} /Kids [{kids}] /Count 20000 >>"
        )
        .into_bytes(),
    ];
    let (result, elapsed) = timed_read(&classic_pdf(&objects, "/Root 1 0 R"), &mut Context::pure());
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(result.unwrap().blocks.is_empty());
    }
    assert_within(elapsed, Duration::from_secs(1));

    // A /RoleMap that maps /X to a 50 KB name, and 20,000 /X elements.
    // Each element used to copy the name as its type.
    let kids = "<< /S /X >> ".repeat(20_000);
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>".to_vec(),
        stream("", b""),
        format!(
            "<< /Type /StructTreeRoot /RoleMap << /X {name} >> /K << /S /Document /K [{kids}] >> >>"
        )
        .into_bytes(),
    ];
    let (result, elapsed) = timed_read(&classic_pdf(&objects, "/Root 1 0 R"), &mut Context::pure());
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(result.unwrap().blocks.is_empty());
    }
    assert_within(elapsed, Duration::from_secs(1));
}

/// Returns a `/ToUnicode` CMap: a `bfrange` of 2-byte codes from `low` to
/// `high` with the destination `destination`, then code `<01>` to `Z`.
fn filler_cmap(low: &str, high: &str, destination: &str) -> Vec<u8> {
    format!(
        "begincmap 1 begincodespacerange <00> <FF> endcodespacerange \
         1 beginbfrange <{low}> <{high}> <{destination}> endbfrange \
         1 beginbfchar <01> <005A> endbfchar endcmap"
    )
    .into_bytes()
}

/// A one-page document. Font `Fn` (n from 1) is a Helvetica font with the
/// CMap `cmaps[n - 1]`.
fn cmap_fonts_pdf(content: &[u8], cmaps: &[Vec<u8>]) -> Vec<u8> {
    let fonts: Vec<String> = (0..cmaps.len())
        .map(|index| format!("/F{} {} 0 R", index + 1, 5 + 2 * index))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << {} >> >> /Contents 4 0 R >>",
            fonts.join(" ")
        )
        .into_bytes(),
        stream("/Filter /FlateDecode", &zlib(content)),
    ];
    for (index, cmap) in cmaps.iter().enumerate() {
        objects.push(
            format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /ToUnicode {} 0 R >>",
                6 + 2 * index
            )
            .into_bytes(),
        );
        objects.push(stream("/Filter /FlateDecode", &zlib(cmap)));
    }
    classic_pdf(&objects, "/Root 1 0 R")
}

#[test]
fn h2_cmap_destinations_and_text_have_limits() {
    // One `bfrange` of 65,535 codes with a 4 KB destination. Each code
    // used to keep the whole destination.
    let cmap = filler_cmap("0000", "FFFE", &"0041".repeat(1024));
    let content = b"BT /F1 12 Tf 72 700 Td <01> Tj ET";
    let (result, elapsed) = timed_read(&cmap_fonts_pdf(content, &[cmap]), &mut Context::pure());
    result.unwrap();
    assert_within(elapsed, Duration::from_secs(1));

    // A range of 49,152 codes with 32 bytes of text each is 1.5 MiB. The
    // CMap keeps 1 MiB, so the parse stops and `<01>` gets no text.
    let cmap = filler_cmap("0000", "BFFF", &"0041".repeat(32));
    let content = b"BT /F1 12 Tf 72 700 Td <01> Tj ET";
    let (doc, _) = read(&cmap_fonts_pdf(content, &[cmap]));
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(!block_text(&doc.blocks).contains('Z'));
    }

    // Each CMap keeps 512 KiB and maps `<01>` to `Z`. All CMaps of the
    // document keep at most 4 MiB, so only the first 7 fonts map `<01>`.
    let cmap = filler_cmap("0100", "40FF", &"0041".repeat(32));
    let mut content = b"BT 12 TL 72 700 Td ".to_vec();
    for font in 1..=10 {
        content.extend(format!("/F{font} 12 Tf <01> Tj T* ").bytes());
    }
    content.extend_from_slice(b"ET");
    let (result, elapsed) = timed_read(
        &cmap_fonts_pdf(&content, &vec![cmap; 10]),
        &mut Context::pure(),
    );
    let doc = result.unwrap();
    assert_within(elapsed, Duration::from_secs(1));
    let text = block_text(&doc.blocks);
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert_eq!(text.matches('Z').count(), 7, "{text}");
    }

    // The reader cuts a destination to 64 bytes: 32 UTF-16 code units.
    let cmap = format!(
        "begincmap 1 begincodespacerange <00> <FF> endcodespacerange \
         1 beginbfchar <01> <{}> endbfchar endcmap",
        "0042".repeat(100)
    )
    .into_bytes();
    let content = b"BT /F1 12 Tf 72 700 Td <01> Tj ET";
    let (doc, _) = read(&cmap_fonts_pdf(content, &[cmap]));
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert_eq!(block_text(&doc.blocks).trim(), "B".repeat(32));
    }
}

#[test]
fn c2_show_stops_at_the_text_budget() {
    // Code `<01>` maps to a long destination, and one `Tj` shows it
    // 100,000 times. The string used to grow to its full size before
    // the budget check, and then the reader dropped all of it.
    let cmap = format!(
        "begincmap 1 begincodespacerange <00> <FF> endcodespacerange \
         1 beginbfchar <01> <{}> endbfchar endcmap",
        "0041".repeat(64)
    )
    .into_bytes();
    let glyphs = [1u8; 100_000];
    let mut content = b"BT /F1 12 Tf 72 700 Td (".to_vec();
    content.extend_from_slice(&glyphs);
    content.extend_from_slice(b") Tj ET");
    let mut context = Context::pure();
    let (result, elapsed) = timed_read(
        &cmap_fonts_pdf(&content, std::slice::from_ref(&cmap)),
        &mut context,
    );
    let doc = result.unwrap();
    assert_within(elapsed, Duration::from_secs(3));
    assert!(has_code(&context, PAGE_TRUNCATED_DIAGNOSTIC_CODE));
    let kept = block_text(&doc.blocks).len();
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(kept > 512 << 10 && kept < 4 << 20, "{kept}");
    }

    // A `TJ` array of 50 such strings. The 5 MB content stream permits
    // about 11 MB of text: 3 strings of 3.2 MB and a part of the fourth
    // string. The array stops at that string.
    let mut content = b"BT /F1 12 Tf 72 700 Td [".to_vec();
    for _ in 0..50 {
        content.push(b'(');
        content.extend_from_slice(&glyphs);
        content.extend_from_slice(b") -10 ");
    }
    content.extend_from_slice(b"] TJ ET");
    let mut context = Context::pure();
    let (result, elapsed) = timed_read(&cmap_fonts_pdf(&content, &[cmap]), &mut context);
    let doc = result.unwrap();
    assert_within(elapsed, Duration::from_secs(3));
    assert!(has_code(&context, PAGE_TRUNCATED_DIAGNOSTIC_CODE));
    let kept = block_text(&doc.blocks).len();
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(kept > 10 << 20 && kept < 12 << 20, "{kept}");
    }
}

#[test]
fn h7_every_content_token_counts() {
    // Operands without operators: the operand tokens count too.
    let content = b"1 ".repeat(1_100_000);
    let mut context = Context::pure();
    let (result, elapsed) = timed_read(&page_pdf(&content, "", &[]), &mut context);
    result.unwrap();
    assert_within(elapsed, Duration::from_secs(5));
    assert!(has_code(&context, PAGE_TRUNCATED_DIAGNOSTIC_CODE));

    // The tokens inside one large array count, so the array stops at the
    // limit.
    let mut content = b"BT /F1 12 Tf 72 700 Td (Before) Tj ET [".to_vec();
    content.extend(b"1 ".repeat(1_100_000));
    content.extend(b"] TJ");
    let mut context = Context::pure();
    let (result, elapsed) = timed_read(&page_pdf(&content, "", &[]), &mut context);
    let doc = result.unwrap();
    assert_within(elapsed, Duration::from_secs(5));
    assert!(has_code(&context, PAGE_TRUNCATED_DIAGNOSTIC_CODE));
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert_eq!(doc.blocks, vec![Block::Para(words("Before"))]);
    }
}

#[test]
fn h7_failed_filter_output_takes_from_the_decode_budget() {
    // Each stream inflates 4 MB and then fails at its predictor. The
    // failed output counts, so the 17th stream passes the 64 MiB budget.
    let bomb = zlib(&vec![0u8; 4 << 20]);
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
    ];
    let refs: Vec<String> = (0..20).map(|index| format!("{} 0 R", 4 + index)).collect();
    objects.push(
        format!(
            "<< /Type /Page /Parent 2 0 R /Contents [{}] >>",
            refs.join(" ")
        )
        .into_bytes(),
    );
    for _ in 0..20 {
        objects.push(stream(
            "/Filter /FlateDecode /DecodeParms << /Predictor 99 >>",
            &bomb,
        ));
    }
    let error = read_error(&classic_pdf(&objects, "/Root 1 0 R"));
    assert!(error.contains("decodes to more than"), "{error}");
}

#[test]
fn h7_failed_lookups_are_cached() {
    // 3,000 streams have /Length 9000 0 R. Object 9000 is a stream with
    // no endstream before 1 MB of other bytes. Each stream used to parse
    // object 9000 again and search the 1 MB.
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
    ];
    let count = 3000;
    let refs: Vec<String> = (0..count)
        .map(|index| format!("{} 0 R", 5 + index))
        .collect();
    objects.push(
        format!(
            "<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 4 0 R >> >> /Contents [{}] >>",
            refs.join(" ")
        )
        .into_bytes(),
    );
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    for index in 0..count {
        let data = if index == 0 {
            "BT /F1 12 Tf 72 700 Td (Cached) Tj ET"
        } else {
            ""
        };
        objects.push(format!("<< /Length 9000 0 R >>\nstream\n{data}\nendstream").into_bytes());
    }
    let mut pdf = classic_pdf(&objects, "/Root 1 0 R");
    let at = pdf.windows(4).position(|window| window == b"xref").unwrap();
    let mut tail = pdf.split_off(at);
    pdf.extend(b"9000 0 obj\n<< >>\nstream\n");
    pdf.extend(vec![b'x'; 1 << 20]);
    pdf.push(b'\n');
    // The cross-reference table moves after the new bytes, so the reader
    // uses the scan of the file.
    tail.splice(0..0, b"\n".iter().copied());
    pdf.extend(tail);
    let (result, elapsed) = timed_read(&pdf, &mut Context::pure());
    let doc = result.unwrap();
    assert_within(elapsed, Duration::from_secs(3));
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert_eq!(doc.blocks, vec![Block::Para(words("Cached"))]);
    }
}

#[test]
fn m1_title_block_removal_is_linear() {
    let count = 40_000;
    let mut content = b"BT /F1 10 Tf 72 2000000 Td (T) Tj 0 -30 Td ".to_vec();
    for _ in 0..count {
        content.extend_from_slice(b"(a) Tj 0 -30 Td ");
    }
    content.extend_from_slice(b"ET");
    let info = format!("<< /Title (T) /Author ({}) >>", "a;".repeat(count));
    let mut pdf = page_pdf(&content, "", &[info.into_bytes()]);
    let at = pdf
        .windows(11)
        .position(|window| window == b"/Root 1 0 R")
        .unwrap();
    pdf.splice(at..at, b"/Info 7 0 R ".iter().copied());
    let (result, elapsed) = timed_read(&pdf, &mut Context::pure());
    let doc = result.unwrap();
    assert_within(elapsed, Duration::from_secs(3));
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(doc.blocks.is_empty(), "{:?}", doc.blocks.first());
    }
}

#[test]
fn m2_tagged_table_spans_take_from_the_cell_budget() {
    let content = b"/TD <</MCID 0>> BDC BT /F1 12 Tf 72 700 Td (One) Tj ET EMC\n\
        /TD <</MCID 1>> BDC BT /F1 12 Tf 300 700 Td (Two) Tj ET EMC\n";
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 6 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream("", content),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /StructTreeRoot /K << /S /Table /K << /S /TR /K [<< /S /TD /Pg 3 0 R /K 0 /A << /ColSpan 1000 >> >> << /S /TD /Pg 3 0 R /K 1 /A << /ColSpan 1000 >> >>] >> >> >>".to_vec(),
    ];
    let pdf = classic_pdf(&objects, "/Root 1 0 R");
    let mut context = Context::pure();
    context.limits.max_table_cells = 100;
    let doc = read_pdf(&pdf, &ReaderOptions::default(), &mut context).unwrap();
    let columns: usize = doc
        .blocks
        .iter()
        .map(|block| match block {
            Block::Table(table) => table.col_specs.len(),
            _ => 0,
        })
        .sum();
    assert!(columns <= 100, "{columns}");
    // With a budget for the spans, the row stays.
    let mut context = Context::pure();
    context.limits.max_table_cells = 2000;
    let doc = read_pdf(&pdf, &ReaderOptions::default(), &mut context).unwrap();
    let Some(Block::Table(table)) = doc.blocks.first() else {
        panic!("{:?}", doc.blocks);
    };
    assert_eq!(table.col_specs.len(), 2000);
}

// Layout-aware untagged PDF reading: multi-column order, running headers/footers,
// footnote reattachment, figure/table caption pairing, and merged-cell tables.

/// Builds a multi-page PDF with Helvetica (`/F1`), Helvetica-Bold (`/F2`), and
/// a 1x1 grayscale image XObject (`/Im1`) available on every page.
fn layout_pages_pdf(contents: &[String]) -> Vec<u8> {
    let count = contents.len();
    let kids: Vec<String> = (0..count)
        .map(|index| format!("{} 0 R", 6 + 2 * index))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {count} /Resources << /Font << /F1 3 0 R /F2 4 0 R >> /XObject << /Im1 5 0 R >> >> /MediaBox [0 0 612 792] >>",
            kids.join(" ")
        )
        .into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>"
            .to_vec(),
        stream(
            "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &[128],
        ),
    ];
    for (index, content) in contents.iter().enumerate() {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>",
                7 + 2 * index
            )
            .into_bytes(),
        );
        objects.push(stream("/Filter /FlateDecode", &zlib(content.as_bytes())));
    }
    classic_pdf(&objects, "/Root 1 0 R")
}

/// Collects all `Inline::Note` bodies in document order.
fn collect_notes(blocks: &[Block], out: &mut Vec<String>) {
    fn walk_inlines(inlines: &[Inline], out: &mut Vec<String>) {
        for inline in inlines {
            match inline {
                Inline::Note(note_blocks) => {
                    out.push(block_text(note_blocks).trim().to_owned());
                }
                Inline::Emph(inner)
                | Inline::Strong(inner)
                | Inline::Superscript(inner)
                | Inline::Subscript(inner) => walk_inlines(inner, out),
                Inline::Span(b) => walk_inlines(&b.1, out),
                Inline::Link(b) => walk_inlines(&b.1, out),
                _ => {}
            }
        }
    }
    for block in blocks {
        match block {
            Block::Plain(inlines) | Block::Para(inlines) => walk_inlines(inlines, out),
            Block::Header(b) => walk_inlines(&b.2, out),
            Block::BlockQuote(inner) => collect_notes(inner, out),
            Block::Div(b) => collect_notes(&b.1, out),
            Block::Figure(b) => {
                collect_notes(&b.1.long, out);
                collect_notes(&b.2, out);
            }
            Block::BulletList(items) => {
                for item in items {
                    collect_notes(item, out);
                }
            }
            Block::OrderedList(b) => {
                for item in &b.1 {
                    collect_notes(item, out);
                }
            }
            Block::Table(table) => {
                collect_notes(&table.caption.long, out);
                for row in table
                    .head
                    .rows
                    .iter()
                    .chain(table.bodies.iter().flat_map(|body| &body.body))
                {
                    for cell in &row.cells {
                        collect_notes(&cell.content, out);
                    }
                }
            }
            _ => {}
        }
    }
}

#[test]
fn academic_paper_layout_two_columns_headers_footers_footnotes_figure_and_table() {
    // Page 1: running header/footer, full-width title + abstract, 2 columns with
    // superscript footnotes, horizontal footnote rules, and an image + Figure 1 caption.
    let page1 = "\
        BT /F1 9 Tf 72 762 Td (Journal of Pure Rust Layout) Tj ET\n\
        BT /F1 9 Tf 288 36 Td (Page i) Tj ET\n\
        BT /F2 18 Tf 72 722 Td (Layout-Aware Reading of Academic Papers) Tj ET\n\
        BT /F1 10 Tf 72 694 Td (Abstract: We recover multi-column reading order, footnotes, figures, and merged tables cleanly.) Tj ET\n\
        BT /F2 12 Tf 72 648 Td (1. Introduction) Tj ET\n\
        BT /F1 10 Tf 72 630 Td (LEFT-1 Papers flow across two columns.) Tj ET\n\
        BT /F1 10 Tf 72 616 Td (True reading order) Tj ET\n\
        BT /F1 6.5 Tf 162 620.5 Td (1) Tj ET\n\
        BT /F1 10 Tf 168 616 Td ( avoids interleaving.) Tj ET\n\
        BT /F1 10 Tf 72 602 Td (LEFT-2 Left prose ends before right.) Tj ET\n\
        BT /F1 10 Tf 72 588 Td (LEFT-3 Paragraphs stay in one column.) Tj ET\n\
        72 140 m 190 140 l S\n\
        BT /F1 6 Tf 72 128.5 Td (1) Tj ET\n\
        BT /F1 8 Tf 78 126 Td (Superscript footnotes reattach cleanly as Pandoc notes.) Tj ET\n\
        BT /F2 12 Tf 320 648 Td (2. Architecture) Tj ET\n\
        BT /F1 10 Tf 320 630 Td (RIGHT-1 Our layout pipeline) Tj ET\n\
        BT /F1 6.5 Tf 456 634.5 Td (*) Tj ET\n\
        BT /F1 10 Tf 462 630 Td ( splits bands.) Tj ET\n\
        BT /F1 10 Tf 320 616 Td (RIGHT-2 Graphics pair with captions.) Tj ET\n\
        BT /F1 10 Tf 320 602 Td (RIGHT-3 Running headers disappear.) Tj ET\n\
        q 190 0 0 75 320 490 cm /Im1 Do Q\n\
        BT /F1 9.5 Tf 320 472 Td (Figure 1: Layout segmentation pipeline.) Tj ET\n\
        320 140 m 440 140 l S\n\
        BT /F1 6 Tf 320 128.5 Td (*) Tj ET\n\
        BT /F1 8 Tf 326 126 Td (Equal contribution by both authors.) Tj ET\n";

    // Page 2: two-column section above a mid-page full-width figure + caption,
    // followed by a two-column section below it.
    let page2 = "\
        BT /F1 9 Tf 72 762 Td (Journal of Pure Rust Layout) Tj ET\n\
        BT /F1 9 Tf 288 36 Td (Page ii) Tj ET\n\
        BT /F1 10 Tf 72 680 Td (TOP-LEFT-1 Top-left prose sentence one.) Tj ET\n\
        BT /F1 10 Tf 72 666 Td (TOP-LEFT-2 Top-left prose sentence two.) Tj ET\n\
        BT /F1 10 Tf 72 652 Td (TOP-LEFT-3 Top-left prose sentence three.) Tj ET\n\
        BT /F1 10 Tf 320 680 Td (TOP-RIGHT-1 Top-right prose sentence one.) Tj ET\n\
        BT /F1 10 Tf 320 666 Td (TOP-RIGHT-2 Top-right prose sentence two.) Tj ET\n\
        BT /F1 10 Tf 320 652 Td (TOP-RIGHT-3 Top-right prose sentence three.) Tj ET\n\
        q 440 0 0 80 72 520 cm /Im1 Do Q\n\
        BT /F1 10 Tf 72 500 Td (Fig. 2. Full-width diagram splitting two-column bands cleanly across the page.) Tj ET\n\
        BT /F1 10 Tf 72 440 Td (BOT-LEFT-1 Bottom-left prose sentence one.) Tj ET\n\
        BT /F1 10 Tf 72 426 Td (BOT-LEFT-2 Bottom-left prose sentence two.) Tj ET\n\
        BT /F1 10 Tf 72 412 Td (BOT-LEFT-3 Bottom-left prose sentence three.) Tj ET\n\
        BT /F1 10 Tf 320 440 Td (BOT-RIGHT-1 Bottom-right prose line one.) Tj ET\n\
        BT /F1 10 Tf 320 426 Td (BOT-RIGHT-2 Bottom-right prose line two.) Tj ET\n\
        BT /F1 10 Tf 320 412 Td (BOT-RIGHT-3 Bottom-right prose line three.) Tj ET\n";

    // Page 3: Table 1 caption above a ruled 3-column, 4-row grid table with
    // header row_span=2 (Model), header col_span=2 (Scores), and body row_span=2 (Alpha).
    let page3 = "\
        BT /F1 9 Tf 72 762 Td (Journal of Pure Rust Layout) Tj ET\n\
        BT /F1 9 Tf 288 36 Td (Page iii) Tj ET\n\
        BT /F1 10 Tf 72 670 Td (Table 1: Benchmark results with merged headers and rows.) Tj ET\n\
        72 650 m 440 650 l S\n\
        200 626 m 440 626 l S\n\
        72 602 m 440 602 l S\n\
        200 578 m 440 578 l S\n\
        72 554 m 440 554 l S\n\
        72 554 m 72 650 l S\n\
        200 554 m 200 650 l S\n\
        320 554 m 320 626 l S\n\
        440 554 m 440 650 l S\n\
        BT /F2 10 Tf 90 622 Td (Model) Tj ET\n\
        BT /F2 10 Tf 295 634 Td (Scores) Tj ET\n\
        BT /F2 10 Tf 220 610 Td (Precision) Tj ET\n\
        BT /F2 10 Tf 340 610 Td (Recall) Tj ET\n\
        BT /F1 10 Tf 90 574 Td (Alpha) Tj ET\n\
        BT /F1 10 Tf 220 586 Td (94.1) Tj ET\n\
        BT /F1 10 Tf 340 586 Td (91.8) Tj ET\n\
        BT /F1 10 Tf 220 562 Td (95.2) Tj ET\n\
        BT /F1 10 Tf 340 562 Td (93.0) Tj ET\n\
        BT /F1 10 Tf 72 520 Td (Concluding remarks follow the benchmark table.) Tj ET\n";

    let pdf = layout_pages_pdf(&[page1.to_owned(), page2.to_owned(), page3.to_owned()]);
    let (doc, context) = read(&pdf);
    assert!(
        context.diagnostics().is_empty(),
        "{:?}",
        context.diagnostics()
    );

    let full_text = block_text(&doc.blocks);
    // 1. Running headers and roman-numeral footers must be stripped cleanly.
    assert!(
        !full_text.contains("Journal of Pure Rust Layout"),
        "running header leaked:\n{full_text}"
    );
    assert!(
        !full_text.contains("Page i"),
        "running footer leaked:\n{full_text}"
    );

    // 2. Reading order across Page 1 (full-width -> left col -> right col) and
    //    Page 2 (top-left -> top-right -> mid-page Figure 2 -> bot-left -> bot-right).
    let milestones = [
        "Layout-Aware Reading of Academic Papers",
        "Abstract:",
        "1. Introduction",
        "LEFT-1",
        "LEFT-3",
        "2. Architecture",
        "RIGHT-1",
        "Figure 1: Layout segmentation pipeline.",
        "TOP-LEFT-1",
        "TOP-RIGHT-1",
        "Fig. 2. Full-width diagram",
        "BOT-LEFT-1",
        "BOT-RIGHT-1",
        "Concluding remarks",
    ];
    let mut prev_pos = 0usize;
    for needle in milestones {
        let pos = full_text
            .find(needle)
            .unwrap_or_else(|| panic!("missing `{needle}` in:\n{full_text}"));
        assert!(
            pos >= prev_pos,
            "out-of-order milestone `{needle}` at {pos} < {prev_pos} in:\n{full_text}"
        );
        prev_pos = pos;
    }

    // 3. Footnotes on Page 1 must be reattached as Inline::Note and not leaked
    //    into raw body prose between left and right columns.
    let mut notes = Vec::new();
    collect_notes(&doc.blocks, &mut notes);
    assert_eq!(
        notes.len(),
        2,
        "expected 2 Inline::Note footnotes: {notes:?}"
    );
    assert!(notes[0].contains("Superscript footnotes reattach cleanly"));
    assert!(notes[1].contains("Equal contribution by both authors"));
    assert!(
        !full_text.contains("Superscript footnotes reattach cleanly"),
        "reattached footnote should only live inside Inline::Note, not body prose"
    );

    // 4. Both figures must be recovered as Block::Figure with captions.
    let figures: Vec<String> = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Figure(fig) => Some(block_text(&fig.1.long).trim().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(
        figures.len(),
        2,
        "expected 2 Block::Figure blocks: {figures:?}"
    );
    assert!(figures[0].contains("Figure 1: Layout segmentation pipeline."));
    assert!(figures[1].contains("Fig. 2. Full-width diagram"));

    // 5. Ruled table on Page 3 must recover Table 1 caption + col_span=2 + row_span=2.
    let Some(Block::Table(table)) = find_block(&doc.blocks, &|b| matches!(b, Block::Table(_)))
    else {
        panic!("expected Block::Table in {:?}", doc.blocks);
    };
    assert!(
        block_text(&table.caption.long).contains("Table 1: Benchmark results"),
        "missing table caption: {:?}",
        table.caption
    );
    assert_eq!(table.col_specs.len(), 3);
    assert_eq!(table.head.rows.len(), 2, "head={:?}", table.head.rows);
    assert_eq!(cell_text(&table.head.rows[0].cells[0]), "Model");
    assert_eq!(table.head.rows[0].cells[0].row_span, 2);
    assert_eq!(table.head.rows[0].cells[0].col_span, 1);
    assert_eq!(cell_text(&table.head.rows[0].cells[1]), "Scores");
    assert_eq!(table.head.rows[0].cells[1].col_span, 2);
    assert_eq!(table.head.rows[0].cells[1].row_span, 1);
    assert_eq!(cell_text(&table.head.rows[1].cells[0]), "Precision");
    assert_eq!(cell_text(&table.head.rows[1].cells[1]), "Recall");

    let body = &table.bodies[0].body;
    assert_eq!(body.len(), 2, "body={body:?}");
    assert_eq!(cell_text(&body[0].cells[0]), "Alpha");
    assert_eq!(body[0].cells[0].row_span, 2);
    assert_eq!(cell_text(&body[0].cells[1]), "94.1");
    assert_eq!(cell_text(&body[0].cells[2]), "91.8");
    assert_eq!(cell_text(&body[1].cells[0]), "95.2");
    assert_eq!(cell_text(&body[1].cells[1]), "93.0");
}

#[test]
fn running_headers_preserve_chapter_headings_and_strip_multi_digit_and_roman() {
    let romans = ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x"];
    let pages: Vec<String> = (1..=10)
        .map(|p| {
            let roman = romans[p - 1];
            format!(
                "BT /F1 9 Tf 72 762 Td (Proceedings of Weavon {p}) Tj ET\n\
                 BT /F2 16 Tf 72 710 Td (Chapter {p}) Tj ET\n\
                 BT /F1 10 Tf 72 670 Td (Unique discussion paragraph for section {p}.) Tj ET\n\
                 BT /F1 9 Tf 290 32 Td (- {roman} -) Tj ET\n"
            )
        })
        .collect();
    let (doc, context) = read(&layout_pages_pdf(&pages));
    assert!(context.diagnostics().is_empty());
    let text = block_text(&doc.blocks);
    assert!(
        !text.contains("Proceedings of Weavon"),
        "multi-digit running headers must be stripped:\n{text}"
    );
    assert!(
        !text.contains("- ix -") && !text.contains("- x -"),
        "roman-numeral footers must be stripped:\n{text}"
    );
    for p in 1..=10 {
        let heading = format!("Chapter {p}");
        assert!(
            text.contains(&heading),
            "legitimate large heading `{heading}` must be preserved:\n{text}"
        );
    }
}

#[test]
fn whitespace_aligned_merged_cell_table_recovers_colspan_and_rowspan() {
    // Unruled whitespace-aligned table with a centered spanning header (col_span=2),
    // a multi-row header cell (row_span=2), a grouped body first-column cell (row_span=2),
    // and a Table 2 caption below the table.
    let content = "\
        BT /F1 10 Tf 72 710 Td (We compare latency quantiles below.) Tj ET\n\
        BT /F2 10 Tf 72 660 Td (System) Tj ET\n\
        BT /F2 10 Tf 232 660 Td (Latency) Tj ET\n\
        BT /F2 10 Tf 190 644 Td (P50) Tj ET\n\
        BT /F2 10 Tf 290 644 Td (P99) Tj ET\n\
        BT /F1 10 Tf 72 626 Td (Weavon) Tj ET\n\
        BT /F1 10 Tf 190 626 Td (1.2) Tj ET\n\
        BT /F1 10 Tf 290 626 Td (2.8) Tj ET\n\
        BT /F1 10 Tf 190 610 Td (1.1) Tj ET\n\
        BT /F1 10 Tf 290 610 Td (2.5) Tj ET\n\
        BT /F1 10 Tf 72 594 Td (Other) Tj ET\n\
        BT /F1 10 Tf 190 594 Td (8.4) Tj ET\n\
        BT /F1 10 Tf 290 594 Td (19.2) Tj ET\n\
        BT /F1 10 Tf 72 566 Td (Table 2. Whitespace table latency comparison.) Tj ET\n";

    let (doc, context) = read(&layout_pages_pdf(&[content.to_owned()]));
    assert!(context.diagnostics().is_empty());
    let Some(Block::Table(table)) = find_block(&doc.blocks, &|b| matches!(b, Block::Table(_)))
    else {
        panic!("expected Block::Table in {:?}", doc.blocks);
    };
    assert!(
        block_text(&table.caption.long).contains("Table 2. Whitespace table latency comparison."),
        "missing caption: {:?}",
        table.caption
    );
    assert_eq!(table.col_specs.len(), 3);
    assert_eq!(table.head.rows.len(), 2, "head={:?}", table.head.rows);
    assert_eq!(cell_text(&table.head.rows[0].cells[0]), "System");
    assert_eq!(table.head.rows[0].cells[0].row_span, 2);
    assert_eq!(cell_text(&table.head.rows[0].cells[1]), "Latency");
    assert_eq!(table.head.rows[0].cells[1].col_span, 2);
    assert_eq!(cell_text(&table.head.rows[1].cells[0]), "P50");
    assert_eq!(cell_text(&table.head.rows[1].cells[1]), "P99");

    let body = &table.bodies[0].body;
    assert_eq!(body.len(), 3, "body={body:?}");
    assert_eq!(cell_text(&body[0].cells[0]), "Weavon");
    assert_eq!(body[0].cells[0].row_span, 2);
    assert_eq!(cell_text(&body[0].cells[1]), "1.2");
    assert_eq!(cell_text(&body[0].cells[2]), "2.8");
    assert_eq!(cell_text(&body[1].cells[0]), "1.1");
    assert_eq!(cell_text(&body[1].cells[1]), "2.5");
    assert_eq!(cell_text(&body[2].cells[0]), "Other");
    assert_eq!(body[2].cells[0].row_span, 1);
}

#[test]
fn three_column_paper_with_centered_title_and_unmatched_footnote() {
    let mut content = String::from("BT /F2 18 Tf 225 730 Td (Three Column Review) Tj ET\n");
    for (tag, x) in [("COL1", 40.0), ("COL2", 220.0), ("COL3", 400.0)] {
        for (i, y) in [680.0, 666.0, 652.0, 638.0].into_iter().enumerate() {
            content.push_str(&format!(
                "BT /F1 10 Tf {x} {y} Td ({tag}-{i} Column prose words here.) Tj ET\n"
            ));
        }
    }
    content.push_str(
        "40 120 m 200 120 l S\n\
         BT /F1 8 Tf 40 106 Td (* Unmatched correspondence footnote at page bottom.) Tj ET\n",
    );
    let (doc, context) = read(&layout_pages_pdf(&[content]));
    assert!(context.diagnostics().is_empty());
    let text = block_text(&doc.blocks);
    let order = [
        "Three Column Review",
        "COL1-0",
        "COL1-3",
        "COL2-0",
        "COL2-3",
        "COL3-0",
        "COL3-3",
        "Unmatched correspondence footnote",
    ];
    let mut prev = 0usize;
    for needle in order {
        let pos = text
            .find(needle)
            .unwrap_or_else(|| panic!("missing `{needle}` in:\n{text}"));
        assert!(pos >= prev, "`{needle}` out of order in:\n{text}");
        prev = pos;
    }
}

#[test]
fn hostile_dense_vector_rules_stay_bounded_and_fast() {
    let mut content = String::from("BT /F1 12 Tf 72 700 Td (Survives dense vector art.) Tj ET\n");
    for i in 0..5000 {
        let y = 100.0 + (i % 500) as f64;
        content.push_str(&format!("72 {y} m 540 {y} l S\n"));
    }
    for i in 0..2000 {
        let x = 72.0 + (i % 400) as f64;
        content.push_str(&format!("{x} 100 30 30 re S\n"));
    }
    let pdf = layout_pages_pdf(&[content]);
    let mut context = Context::pure();
    let (result, elapsed) = timed_read(&pdf, &mut context);
    let doc = result.unwrap();
    assert_within(elapsed, Duration::from_secs(2));
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(block_text(&doc.blocks).contains("Survives dense vector art."));
    }
}

/// Asserts that every section and row of `table` satisfies the exact Pandoc
/// grid invariant: `sum(col_span) + carried_row_spans == col_specs.len()`,
/// with no overlapping spans and no `row_span` extending past its section end.
fn assert_pandoc_table_grid_invariant(table: &Table) {
    let ncols = table.col_specs.len();
    let check_section = |label: &str, rows: &[Row]| {
        let mut carried = vec![0usize; ncols];
        for (ri, row) in rows.iter().enumerate() {
            let carried_count = carried.iter().filter(|&&rem| rem > 0).count();
            let mut emitted_cols = 0usize;
            let mut col = 0usize;
            for cell in &row.cells {
                assert!(
                    cell.col_span >= 1 && cell.row_span >= 1,
                    "{label} row {ri}: non-positive span {:?}",
                    cell
                );
                let cs = cell.col_span as usize;
                let rs = cell.row_span as usize;
                while col < ncols && carried[col] > 0 {
                    col += 1;
                }
                assert!(
                    col + cs <= ncols,
                    "{label} row {ri}: cell at col {col} with col_span {cs} exceeds {ncols}"
                );
                assert!(
                    carried[col..col + cs].iter().all(|&rem| rem == 0),
                    "{label} row {ri}: col_span overlaps carried row_span at col {col}..{}",
                    col + cs
                );
                for slot in &mut carried[col..col + cs] {
                    *slot = rs;
                }
                emitted_cols += cs;
                col += cs;
            }
            assert_eq!(
                carried_count + emitted_cols,
                ncols,
                "{label} row {ri}: carried={carried_count} + emitted={emitted_cols} != {ncols}"
            );
            for slot in &mut carried {
                *slot = slot.saturating_sub(1);
            }
        }
        assert!(
            carried.iter().all(|&rem| rem == 0),
            "{label}: row_span overflowed section end: {carried:?}"
        );
    };
    check_section("head", &table.head.rows);
    for (bi, body) in table.bodies.iter().enumerate() {
        check_section(&format!("body[{bi}].head"), &body.head);
        check_section(&format!("body[{bi}].body"), &body.body);
    }
    check_section("foot", &table.foot.rows);
}

#[test]
fn running_headers_do_not_strip_distinct_roman_body_lines() {
    // Three pages whose body text starts in the top band (y = 720, body size 10pt)
    // with `Treatment group I`, `Treatment group II`, `Treatment group III`, plus
    // a genuine smaller-font Roman footer `Page iv`/`v`/`vi` that must be stripped.
    let pages: Vec<String> = [("I", "iv"), ("II", "v"), ("III", "vi")]
        .into_iter()
        .map(|(group, page_roman)| {
            format!(
                "BT /F1 10 Tf 72 720 Td (Treatment group {group}) Tj ET\n\
                 BT /F1 10 Tf 72 706 Td (Observed clinical outcomes for cohort {group} remain distinct.) Tj ET\n\
                 BT /F1 9 Tf 288 36 Td (Page {page_roman}) Tj ET\n"
            )
        })
        .collect();
    let (doc, context) = read(&layout_pages_pdf(&pages));
    assert!(context.diagnostics().is_empty());
    let text = block_text(&doc.blocks);
    for group in [
        "Treatment group I",
        "Treatment group II",
        "Treatment group III",
    ] {
        assert!(
            text.contains(group),
            "body line `{group}` must not be stripped as a running header:\n{text}"
        );
    }
    assert!(
        !text.contains("Page iv") && !text.contains("Page v") && !text.contains("Page vi"),
        "genuine running Roman-numeral footer must still be stripped:\n{text}"
    );
}

#[test]
fn whitespace_table_header_row2_colspan_preserves_grid_invariant() {
    // 3-column whitespace-aligned table with a 2-row bold header where row 2
    // spans columns 1-2 (`col_span = 2`), so row 1 column 2 must NOT extend
    // `row_span = 2` into the occupied slot.
    let content = "\
        BT /F2 10 Tf 72 660 Td (Metric) Tj ET\n\
        BT /F2 10 Tf 190 660 Td (Baseline) Tj ET\n\
        BT /F2 10 Tf 320 660 Td (Target) Tj ET\n\
        BT /F2 10 Tf 115 644 Td (Primary Scores) Tj ET\n\
        BT /F2 10 Tf 320 644 Td (Unit) Tj ET\n\
        BT /F1 10 Tf 72 626 Td (Latency) Tj ET\n\
        BT /F1 10 Tf 190 626 Td (1.2) Tj ET\n\
        BT /F1 10 Tf 320 626 Td (ms) Tj ET\n\
        BT /F1 10 Tf 72 610 Td (Memory) Tj ET\n\
        BT /F1 10 Tf 190 610 Td (48) Tj ET\n\
        BT /F1 10 Tf 320 610 Td (MB) Tj ET\n";

    let (doc, context) = read(&layout_pages_pdf(&[content.to_owned()]));
    assert!(context.diagnostics().is_empty());
    let Some(Block::Table(table)) = find_block(&doc.blocks, &|b| matches!(b, Block::Table(_)))
    else {
        panic!("expected Block::Table in {:?}", doc.blocks);
    };
    assert_eq!(table.col_specs.len(), 3);
    assert_eq!(table.head.rows.len(), 2, "head={:?}", table.head.rows);
    assert_pandoc_table_grid_invariant(table);
    assert_eq!(table.head.rows[0].cells.len(), 3);
    assert_eq!(table.head.rows[0].cells[1].row_span, 1);
    assert_eq!(table.head.rows[1].cells.len(), 2);
    assert_eq!(cell_text(&table.head.rows[1].cells[0]), "Primary Scores");
    assert_eq!(table.head.rows[1].cells[0].col_span, 2);
    assert_eq!(cell_text(&table.head.rows[1].cells[1]), "Unit");
    assert_eq!(table.head.rows[1].cells[1].col_span, 1);
}

#[test]
fn wide_two_column_ruled_table_with_sentences_stays_intact_and_unsplit() {
    // Two-column prose above, a wide full-width 2-column ruled table whose cells
    // hold multi-word sentences (>= 10 * body wide per column), and two-column
    // prose below. XY-cut must keep the ruled table intact as a single table
    // instead of splitting it into two prose columns.
    let content = "\
        BT /F1 10 Tf 72 720 Td (TOP-L1 Left column intro sentence one.) Tj ET\n\
        BT /F1 10 Tf 72 706 Td (TOP-L2 Left column intro sentence two.) Tj ET\n\
        BT /F1 10 Tf 72 692 Td (TOP-L3 Left column intro sentence three.) Tj ET\n\
        BT /F1 10 Tf 316 720 Td (TOP-R1 Right column intro sentence one.) Tj ET\n\
        BT /F1 10 Tf 316 706 Td (TOP-R2 Right column intro sentence two.) Tj ET\n\
        BT /F1 10 Tf 316 692 Td (TOP-R3 Right column intro sentence three.) Tj ET\n\
        72 640 m 540 640 l S\n\
        72 616 m 540 616 l S\n\
        72 588 m 540 588 l S\n\
        72 560 m 540 560 l S\n\
        72 560 m 72 640 l S\n\
        304 560 m 304 640 l S\n\
        540 560 m 540 640 l S\n\
        BT /F2 10 Tf 80 624 Td (Approach Description Summary) Tj ET\n\
        BT /F2 10 Tf 314 624 Td (Observed Tradeoff Discussion) Tj ET\n\
        BT /F1 10 Tf 80 598 Td (Rule layout preserves grids cleanly.) Tj ET\n\
        BT /F1 10 Tf 314 598 Td (Pure Rust needs zero OCR binaries.) Tj ET\n\
        BT /F1 10 Tf 80 570 Td (Box guards stop splitting table cells.) Tj ET\n\
        BT /F1 10 Tf 314 570 Td (Prose bands still read in true order.) Tj ET\n\
        BT /F1 10 Tf 72 500 Td (BOT-L1 Left column closing sentence one.) Tj ET\n\
        BT /F1 10 Tf 72 486 Td (BOT-L2 Left column closing sentence two.) Tj ET\n\
        BT /F1 10 Tf 72 472 Td (BOT-L3 Left column closing sentence three.) Tj ET\n\
        BT /F1 10 Tf 316 500 Td (BOT-R1 Right column closing sentence one.) Tj ET\n\
        BT /F1 10 Tf 316 486 Td (BOT-R2 Right column closing sentence two.) Tj ET\n\
        BT /F1 10 Tf 316 472 Td (BOT-R3 Right column closing sentence three.) Tj ET\n";

    let (doc, context) = read(&layout_pages_pdf(&[content.to_owned()]));
    assert!(context.diagnostics().is_empty());

    let tables: Vec<&Table> = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Table(t) => Some(t.as_ref()),
            _ => None,
        })
        .collect();
    assert_eq!(
        tables.len(),
        1,
        "expected 1 intact wide ruled table, got blocks: {:?}",
        doc.blocks
    );
    let table = tables[0];
    assert_eq!(table.col_specs.len(), 2);
    assert_pandoc_table_grid_invariant(table);
    assert_eq!(table.head.rows.len(), 1);
    assert_eq!(table.bodies[0].body.len(), 2);
    assert!(cell_text(&table.bodies[0].body[0].cells[0]).contains("preserves grids cleanly"));
    assert!(cell_text(&table.bodies[0].body[0].cells[1]).contains("zero OCR binaries"));

    let full_text = block_text(&doc.blocks);
    let order = [
        "TOP-L1",
        "TOP-L3",
        "TOP-R1",
        "TOP-R3",
        "Approach Description Summary",
        "BOT-L1",
        "BOT-L3",
        "BOT-R1",
        "BOT-R3",
    ];
    let mut prev = 0usize;
    for needle in order {
        let pos = full_text
            .find(needle)
            .unwrap_or_else(|| panic!("missing `{needle}` in:\n{full_text}"));
        assert!(pos >= prev, "`{needle}` out of order in:\n{full_text}");
        prev = pos;
    }
}

#[test]
fn footnotes_ignore_math_exponents_before_real_reference() {
    // Both Unicode `x²` (`\262` in WinAnsi) and a raised superscript `a² + b²`
    // appear before the real footnote `2` reference on `claim²`. The math
    // exponents must remain intact while footnote `2` attaches to `claim`.
    let content = "\
        BT /F1 10 Tf 72 680 Td (We first evaluate x\\262 and a) Tj ET\n\
        BT /F1 6.5 Tf 205 684.5 Td (2) Tj ET\n\
        BT /F1 10 Tf 211 680 Td ( + b) Tj ET\n\
        BT /F1 6.5 Tf 230 684.5 Td (2) Tj ET\n\
        BT /F1 10 Tf 236 680 Td ( before confirming the main claim) Tj ET\n\
        BT /F1 6.5 Tf 385 684.5 Td (2) Tj ET\n\
        BT /F1 10 Tf 391 680 Td ( in this study.) Tj ET\n\
        72 140 m 210 140 l S\n\
        BT /F1 6 Tf 72 128.5 Td (2) Tj ET\n\
        BT /F1 8 Tf 78 126 Td (Verified independently across all three benchmarks.) Tj ET\n";

    let (doc, context) = read(&layout_pages_pdf(&[content.to_owned()]));
    assert!(context.diagnostics().is_empty());

    let mut notes = Vec::new();
    collect_notes(&doc.blocks, &mut notes);
    assert_eq!(notes.len(), 1, "expected 1 attached footnote: {notes:?}");
    assert!(notes[0].contains("Verified independently across all three benchmarks."));

    // Verify `x²` stayed intact and the Inline::Note follows `claim`, not `x`/`a`/`b`.
    let Some(Block::Para(inlines)) = doc.blocks.first() else {
        panic!("expected Para, got {:?}", doc.blocks);
    };
    let rendered = weavon_core::shared::stringify(inlines);
    assert!(
        rendered.contains("x\u{00B2}"),
        "Unicode math exponent x² must remain intact: {rendered:?}"
    );
    let note_pos = inlines
        .iter()
        .position(|i| matches!(i, Inline::Note(_)))
        .expect("Inline::Note in paragraph");
    let before_note = weavon_core::shared::stringify(&inlines[..note_pos]);
    assert!(
        before_note.ends_with("claim"),
        "footnote 2 must attach to `claim`, not math variable; before_note={before_note:?}"
    );
}

#[test]
fn rotated_rect_and_fill_only_line_do_not_create_phantom_ruled_table() {
    // Rotated stroked rectangles plus fill-only 2-point `m`+`l` `f` segments
    // around prose must not produce phantom rules or a false ruled table.
    let content = "\
        q 0.7071 0.7071 -0.7071 0.7071 200 600 cm 0 0 120 80 re S Q\n\
        72 680 m 400 680 l f\n\
        72 650 m 400 650 l F\n\
        72 620 m 400 620 l f*\n\
        72 620 m 72 680 l f\n\
        240 620 m 240 680 l f\n\
        400 620 m 400 680 l f\n\
        BT /F1 10 Tf 80 660 Td (Alpha text) Tj ET\n\
        BT /F1 10 Tf 250 660 Td (Beta text) Tj ET\n\
        BT /F1 10 Tf 80 632 Td (Gamma paragraph continues cleanly without phantom rules.) Tj ET\n";

    let (doc, context) = read(&layout_pages_pdf(&[content.to_owned()]));
    assert!(context.diagnostics().is_empty());
    assert!(
        !doc.blocks.iter().any(|b| matches!(b, Block::Table(_))),
        "rotated rects and fill-only 2-point lines must not trigger a ruled table: {:?}",
        doc.blocks
    );
    assert!(block_text(&doc.blocks).contains("Gamma paragraph continues cleanly"));
}

#[test]
fn table_caption_between_two_tables_pairs_with_closest_table() {
    // Table 1 sits at y = 620..680; `Table 2:` caption sits at y = 570 (gap 40pt
    // below Table 1, within max_table_gap = 60pt, but only 10pt above Table 2
    // at y = 500..560). The caption must pair with the closer Table 2.
    let content = "\
        72 680 m 320 680 l S\n\
        72 650 m 320 650 l S\n\
        72 620 m 320 620 l S\n\
        72 620 m 72 680 l S\n\
        196 620 m 196 680 l S\n\
        320 620 m 320 680 l S\n\
        BT /F2 10 Tf 84 660 Td (FirstA) Tj ET\n\
        BT /F2 10 Tf 208 660 Td (FirstB) Tj ET\n\
        BT /F1 10 Tf 84 630 Td (One) Tj ET\n\
        BT /F1 10 Tf 208 630 Td (10) Tj ET\n\
        BT /F1 10 Tf 72 570 Td (Table 2: Closer caption belongs to second table.) Tj ET\n\
        72 560 m 320 560 l S\n\
        72 530 m 320 530 l S\n\
        72 500 m 320 500 l S\n\
        72 500 m 72 560 l S\n\
        196 500 m 196 560 l S\n\
        320 500 m 320 560 l S\n\
        BT /F2 10 Tf 84 540 Td (SecondA) Tj ET\n\
        BT /F2 10 Tf 208 540 Td (SecondB) Tj ET\n\
        BT /F1 10 Tf 84 510 Td (Two) Tj ET\n\
        BT /F1 10 Tf 208 510 Td (20) Tj ET\n";

    let (doc, context) = read(&layout_pages_pdf(&[content.to_owned()]));
    assert!(context.diagnostics().is_empty());
    let tables: Vec<&Table> = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            Block::Table(t) => Some(t.as_ref()),
            _ => None,
        })
        .collect();
    assert_eq!(tables.len(), 2, "expected 2 tables: {:?}", doc.blocks);
    assert!(
        tables[0].caption.long.is_empty(),
        "earlier farther table must NOT steal Table 2's caption: {:?}",
        tables[0].caption
    );
    assert!(
        block_text(&tables[1].caption.long)
            .contains("Table 2: Closer caption belongs to second table."),
        "closer second table must receive Table 2 caption: {:?}",
        tables[1].caption
    );
}

#[test]
fn figure_block_does_not_duplicate_caption_in_image_alt() {
    let content = "\
        q 240 0 0 90 72 560 cm /Im1 Do Q\n\
        BT /F1 10 Tf 72 540 Td (Figure 1: Unique diagram caption without duplication.) Tj ET\n";
    let (doc, context) = read(&layout_pages_pdf(&[content.to_owned()]));
    assert!(context.diagnostics().is_empty());

    let Some(Block::Figure(fig)) = find_block(&doc.blocks, &|b| matches!(b, Block::Figure(_)))
    else {
        panic!("expected Block::Figure in {:?}", doc.blocks);
    };
    let cap_text = block_text(&fig.1.long);
    assert!(cap_text.contains("Figure 1: Unique diagram caption without duplication."));
    // Image placeholder alt text must not duplicate the full caption.
    if let [Block::Plain(inlines)] = fig.2.as_slice()
        && let [Inline::Image(img)] = inlines.as_slice()
    {
        assert!(
            img.1.is_empty(),
            "figure image alt should be empty when caption holds full text: {:?}",
            img.1
        );
    }
    let flat = weavon_core::shared::stringify_blocks(&doc.blocks);
    assert_eq!(
        flat.matches("Unique diagram caption without duplication.")
            .count(),
        1,
        "caption text must appear once, not duplicated: {flat:?}"
    );
}

#[test]
fn round_trip_preserves_spaces_around_inline_links_and_internal_dest_targets() {
    let input = Pandoc {
        meta: Meta::default(),
        blocks: vec![
            Block::Para(vec![
                Inline::Str("See".into()),
                Inline::Space,
                Inline::link(
                    Attr::default(),
                    words("the report"),
                    Target::new("https://example.com", ""),
                ),
                Inline::Space,
                Inline::Str("now.".into()),
            ]),
            Block::Para(vec![Inline::link(
                Attr::default(),
                words("Jump"),
                Target::new("#dest", ""),
            )]),
            Block::header(
                1,
                Attr::new("dest", Vec::new(), Vec::new()),
                words("Destination"),
            ),
        ],
    };
    let mut write_ctx = Context::pure();
    let pdf = write_embedded_pdf(&input, &EmbeddedPdfOptions::default(), &mut write_ctx).unwrap();
    let (round_tripped, read_ctx) = read(&pdf);
    assert!(
        read_ctx.diagnostics().is_empty(),
        "{:?}",
        read_ctx.diagnostics()
    );
    assert_eq!(
        round_tripped.blocks[0],
        Block::Para(vec![
            Inline::Str("See".into()),
            Inline::Space,
            Inline::link(
                Attr::default(),
                words("the report"),
                Target::new("https://example.com", ""),
            ),
            Inline::Space,
            Inline::Str("now.".into()),
        ]),
        "spaces before and after inline link must be preserved: {:?}",
        round_tripped.blocks
    );
    assert_eq!(
        round_tripped.blocks[1],
        Block::Para(vec![Inline::link(
            Attr::default(),
            words("Jump"),
            Target::new("#dest", ""),
        )]),
        "internal /Dest link must resolve to #dest: {:?}",
        round_tripped.blocks
    );
    assert_eq!(
        round_tripped.blocks[2],
        Block::header(
            1,
            Attr::new("dest", Vec::new(), Vec::new()),
            words("Destination"),
        ),
        "target heading must preserve #dest anchor: {:?}",
        round_tripped.blocks
    );

    // Also verify third-party PDFs with `/A << /S /GoTo /D [page /XYZ ...] >>` and
    // named `/Dest (named-target)` without `/Names /Dests`.
    let content = b"/P <</MCID 0>> BDC BT /F1 11 Tf 72 720 Td (Go ) Tj ET EMC \
                    /Link <</MCID 1>> BDC BT /F1 11 Tf 90 720 Td (there) Tj ET EMC \
                    /P <</MCID 2>> BDC BT /F1 11 Tf 125 720 Td ( or ) Tj ET EMC \
                    /Link <</MCID 3>> BDC BT /F1 11 Tf 145 720 Td (named) Tj ET EMC \
                    /H1 <</MCID 4>> BDC BT /F1 18 Tf 72 640 Td (Target Heading) Tj ET EMC";
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 7 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 612 792] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R /Annots [6 0 R 14 0 R] >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream("", content),
        b"<< /Type /Annot /Subtype /Link /Rect [90 715 125 732] /A << /S /GoTo /D [3 0 R /XYZ 72 652 null] >> >>".to_vec(),
        b"<< /Type /StructTreeRoot /K [8 0 R 13 0 R] >>".to_vec(),
        b"<< /Type /StructElem /S /P /Pg 3 0 R /K [0 9 0 R 2 11 0 R] >>".to_vec(),
        b"<< /Type /StructElem /S /Link /Pg 3 0 R /K [1 10 0 R] >>".to_vec(),
        b"<< /Type /OBJR /Pg 3 0 R /Obj 6 0 R >>".to_vec(),
        b"<< /Type /StructElem /S /Link /Pg 3 0 R /K [3 12 0 R] >>".to_vec(),
        b"<< /Type /OBJR /Pg 3 0 R /Obj 14 0 R >>".to_vec(),
        b"<< /Type /StructElem /S /H1 /Pg 3 0 R /K [4] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Link /Rect [145 715 180 732] /Dest (named-target) >>".to_vec(),
    ];
    let (ext_doc, _) = read(&classic_pdf(&objects, "/Root 1 0 R"));
    assert_eq!(
        ext_doc.blocks[0],
        Block::Para(vec![
            Inline::Str("Go".into()),
            Inline::Space,
            Inline::link(
                Attr::default(),
                words("there"),
                Target::new("#target-heading", ""),
            ),
            Inline::Space,
            Inline::Str("or".into()),
            Inline::Space,
            Inline::link(
                Attr::default(),
                words("named"),
                Target::new("#named-target", ""),
            ),
        ]),
        "third-party /GoTo and named /Dest links must resolve cleanly: {:?}",
        ext_doc.blocks
    );
}

#[test]
fn round_trip_preserves_rtl_hebrew_and_arabic_logical_order_without_code_wrapping() {
    // 1. Embedded PDF Hebrew round-trip (Arimo embeds Hebrew glyphs natively).
    let heb_doc = Pandoc {
        meta: Meta::default(),
        blocks: vec![Block::Para(vec![Inline::Str("עברית".into())])],
    };
    let mut ctx = Context::pure();
    let pdf = write_embedded_pdf(&heb_doc, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
    let (parsed, _) = read(&pdf);
    assert_eq!(
        parsed.blocks,
        vec![Block::Para(vec![Inline::Str("עברית".into())])],
        "Hebrew round-trip must return logical order, not reversed: {:?}",
        parsed.blocks
    );

    // 2. Synthetic PDF with visual-order Arabic using a proportional Unicode font (`ArialUnicodeMS`).
    // Visual order of "مرحبا بالعالم": ملاعلاب ابحرم
    let to_unicode = b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
        1 begincodespacerange <0001> <0020> endcodespacerange \
        9 beginbfchar \
        <0001> <0645> \
        <0002> <0644> \
        <0003> <0627> \
        <0004> <0639> \
        <0005> <0628> \
        <0006> <0020> \
        <0007> <062D> \
        <0008> <0631> \
        endbfchar endcmap CMapName currentdict /CMap defineresource pop end end";
    // Visual glyphs: م ل ا ع ل ا ب ' ' ا ب ح ر م
    let arabic_stream =
        b"BT /F1 12 Tf 72 700 Td <0001000200030004000200030005000600030005000700080001> Tj ET";
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 612 792] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 4 0 R >> >> /Contents 7 0 R >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type0 /BaseFont /ABCDEF+ArialUnicodeMS /Encoding /Identity-H /DescendantFonts [5 0 R] /ToUnicode 6 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /ABCDEF+ArialUnicodeMS /DW 600 >>"
            .to_vec(),
        stream("", to_unicode),
        stream("", arabic_stream),
    ];
    let (arabic_doc, _) = read(&classic_pdf(&objects, "/Root 1 0 R"));
    assert_eq!(
        arabic_doc.blocks,
        vec![Block::Para(vec![
            Inline::Str("مرحبا".into()),
            Inline::Space,
            Inline::Str("بالعالم".into()),
        ])],
        "Arabic in proportional ArialUnicodeMS must be logical Unicode text, never Inline::Code: {:?}",
        arabic_doc.blocks
    );
}

#[test]
fn rejects_truncated_pdf_with_missing_pages_tree() {
    let corrupt = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n%%EOF";
    let mut context = Context::pure();
    let err = read_pdf(corrupt, &ReaderOptions::default(), &mut context).unwrap_err();
    assert!(
        matches!(err, weavon_core::Error::Parse(_)),
        "expected Error::Parse on truncated PDF with missing /Pages, got: {err:?}"
    );
}

#[test]
fn round_trip_preserves_definition_list_terms() {
    let input = Pandoc {
        meta: Meta::default(),
        blocks: vec![Block::DefinitionList(vec![
            (
                words("Term 1"),
                vec![vec![Block::Plain(words("Definition A"))]],
            ),
            (
                words("Term 2"),
                vec![vec![Block::Plain(words("Definition B"))]],
            ),
        ])],
    };
    let mut write_ctx = Context::pure();
    let pdf = write_embedded_pdf(&input, &EmbeddedPdfOptions::default(), &mut write_ctx).unwrap();
    let (parsed, read_ctx) = read(&pdf);
    assert!(
        read_ctx.diagnostics().is_empty(),
        "{:?}",
        read_ctx.diagnostics()
    );
    assert_eq!(
        parsed.blocks,
        vec![Block::DefinitionList(vec![
            (
                words("Term 1"),
                vec![vec![Block::Plain(words("Definition A"))]],
            ),
            (
                words("Term 2"),
                vec![vec![Block::Plain(words("Definition B"))]],
            ),
        ])],
        "DefinitionList terms must survive embedded PDF -> PDF reader round-trip: {:?}",
        parsed.blocks
    );
}

#[test]
fn round_trip_footnote_links_resolve_to_matching_note_anchor_not_page_1() {
    let input = Pandoc {
        meta: Meta::default(),
        blocks: vec![Block::Para(vec![
            Inline::Str("Claim".into()),
            Inline::Note(vec![Block::Para(words("Supporting footnote detail."))]),
        ])],
    };
    let mut write_ctx = Context::pure();
    let pdf = write_embedded_pdf(&input, &EmbeddedPdfOptions::default(), &mut write_ctx).unwrap();
    let (parsed, read_ctx) = read(&pdf);
    assert!(
        read_ctx.diagnostics().is_empty(),
        "{:?}",
        read_ctx.diagnostics()
    );

    let mut link_urls = Vec::new();
    let mut div_ids = Vec::new();
    fn collect_links(inlines: &[Inline], urls: &mut Vec<String>) {
        for inline in inlines {
            match inline {
                Inline::Link(b) => {
                    urls.push(b.2.url.to_string());
                    collect_links(&b.1, urls);
                }
                Inline::Emph(xs)
                | Inline::Strong(xs)
                | Inline::Superscript(xs)
                | Inline::Subscript(xs) => collect_links(xs, urls),
                Inline::Span(b) => collect_links(&b.1, urls),
                _ => {}
            }
        }
    }
    for block in &parsed.blocks {
        match block {
            Block::Para(xs) | Block::Plain(xs) => collect_links(xs, &mut link_urls),
            Block::Div(b) if !b.0.id.is_empty() => {
                div_ids.push(b.0.id.to_string());
            }
            _ => {}
        }
    }
    assert!(
        !link_urls.iter().any(|u| u.starts_with("#page-")),
        "footnote link must not degrade to broken #page-N: {link_urls:?}"
    );
    assert!(
        link_urls.contains(&"#fn1".to_owned()) && div_ids.contains(&"fn1".to_owned()),
        "expected matching #fn1 link and fn1 anchor div; urls={link_urls:?}, ids={div_ids:?}"
    );
}

#[test]
fn scanned_image_only_pdf_with_artifact_or_margin_page_number_warns_needs_ocr() {
    // 1. Weavon-generated image-only PDF with default artifact page number `1`.
    let jpeg_bytes = include_bytes!("fixtures/rgb.jpg");
    let input = Pandoc {
        meta: Meta::default(),
        blocks: vec![Block::Para(vec![Inline::image(
            Attr::default(),
            Vec::new(),
            Target::new("scan.jpg", ""),
        )])],
    };
    let mut write_ctx = Context::pure();
    write_ctx.media.insert(
        "scan.jpg",
        weavon_core::MediaItem {
            mime_type: "image/jpeg".into(),
            contents: jpeg_bytes.to_vec(),
        },
    );
    let pdf = write_embedded_pdf(&input, &EmbeddedPdfOptions::default(), &mut write_ctx).unwrap();
    let (_doc, read_ctx) = read(&pdf);
    assert!(
        read_ctx
            .diagnostics()
            .iter()
            .any(|d| d.code == weavon_pdf::SCANNED_PAGE_DIAGNOSTIC_CODE),
        "Weavon image-only PDF with artifact page number must fire W_PDF_SCANNED_PAGE_NEEDS_OCR: {:?}",
        read_ctx.diagnostics()
    );

    // 2. Untagged image-only PDF with a bare bottom-margin page number `1`.
    let content = "q 400 0 0 500 100 150 cm /Im1 Do Q\nBT /F1 9 Tf 300 36 Td (1) Tj ET\n";
    let (_doc2, read_ctx2) = read(&layout_pages_pdf(&[content.to_owned()]));
    assert!(
        read_ctx2
            .diagnostics()
            .iter()
            .any(|d| d.code == weavon_pdf::SCANNED_PAGE_DIAGNOSTIC_CODE),
        "untagged image-only PDF with lone margin page number must fire W_PDF_SCANNED_PAGE_NEEDS_OCR: {:?}",
        read_ctx2.diagnostics()
    );
}

#[test]
fn dehyphenation_preserves_compound_hyphens_and_dehyphenates_split_words() {
    let content = "\
        BT /F1 11 Tf 72 700 Td (See cross-) Tj ET\n\
        BT /F1 11 Tf 72 684 Td (references and self-) Tj ET\n\
        BT /F1 11 Tf 72 668 Td (contained docu-) Tj ET\n\
        BT /F1 11 Tf 72 652 Td (mentation and twenty-) Tj ET\n\
        BT /F1 11 Tf 72 636 Td (four up-to-) Tj ET\n\
        BT /F1 11 Tf 72 620 Td (date multi-) Tj ET\n\
        BT /F1 11 Tf 72 604 Td (ple real-) Tj ET\n\
        BT /F1 11 Tf 72 588 Td (ized second-) Tj ET\n\
        BT /F1 11 Tf 72 572 Td (ary multi-) Tj ET\n\
        BT /F1 11 Tf 72 556 Td (column real-) Tj ET\n\
        BT /F1 11 Tf 72 540 Td (time items.) Tj ET\n";
    let (parsed, ctx) = read(&layout_pages_pdf(&[content.to_owned()]));
    assert!(ctx.diagnostics().is_empty(), "{:?}", ctx.diagnostics());
    let flat = weavon_core::shared::stringify_blocks(&parsed.blocks);
    assert!(flat.contains("cross-references"), "got: {flat:?}");
    assert!(flat.contains("self-contained"), "got: {flat:?}");
    assert!(flat.contains("documentation"), "got: {flat:?}");
    assert!(flat.contains("twenty-four"), "got: {flat:?}");
    assert!(flat.contains("up-to-date"), "got: {flat:?}");
    assert!(
        flat.contains("multiple"),
        "multi- + ple must rejoin cleanly, got: {flat:?}"
    );
    assert!(
        flat.contains("realized"),
        "real- + ized must rejoin cleanly, got: {flat:?}"
    );
    assert!(
        flat.contains("secondary"),
        "second- + ary must rejoin cleanly, got: {flat:?}"
    );
    assert!(flat.contains("multi-column"), "got: {flat:?}");
    assert!(flat.contains("real-time"), "got: {flat:?}");
}

#[test]
fn round_trip_preserves_vector_math_actual_text_symbols() {
    let input = Pandoc {
        meta: Meta::default(),
        blocks: vec![Block::Para(vec![
            Inline::Str("Check".into()),
            Inline::Space,
            Inline::Math(
                weavon_ast::MathType::InlineMath,
                r"x \in S, \nabla f = \emptyset".into(),
            ),
            Inline::Space,
            Inline::Str("done.".into()),
        ])],
    };
    let mut write_ctx = Context::pure();
    let pdf = write_embedded_pdf(&input, &EmbeddedPdfOptions::default(), &mut write_ctx).unwrap();
    let (parsed, read_ctx) = read(&pdf);
    assert!(
        read_ctx.diagnostics().is_empty(),
        "{:?}",
        read_ctx.diagnostics()
    );
    let flat = weavon_core::shared::stringify_blocks(&parsed.blocks);
    for sym in ['\u{2208}', '\u{2207}', '\u{2205}'] {
        assert!(
            flat.contains(sym),
            "vector math symbol U+{:04X} ({sym}) must survive PDF round-trip via /ActualText; got: {flat:?}",
            sym as u32
        );
    }
}

#[test]
fn footnote_link_prefers_exact_note_anchor_over_nearby_heading() {
    // Build a tagged PDF where an H2 heading sits at y=120 and a footnote Note sits at y=100
    // (only 20pt apart — inside the 30pt heading window), with a link annotation explicitly
    // targeting y=100. The link must resolve to the exact footnote anchor, not the heading.
    let stream = "\
        /P << /MCID 0 >> BDC BT /F1 11 Tf 72 700 Td (Ref) Tj ET EMC\n\
        /Link << /MCID 1 >> BDC BT /F1 8 Tf 92 704 Td (1) Tj ET EMC\n\
        /H2 << /MCID 2 >> BDC BT /F1 14 Tf 72 120 Td (Nearby Heading) Tj ET EMC\n\
        /Note << /MCID 3 >> BDC BT /F1 9 Tf 72 100 Td (1 Footnote body.) Tj ET EMC\n";
    let stream_obj = format!(
        "<< /Length {} >>\nstream\n{stream}\nendstream",
        stream.len()
    );
    let objs: Vec<Vec<u8>> = [
        "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 6 0 R /MarkInfo << /Marked true >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R /Annots [12 0 R] >>",
        &stream_obj,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [7 0 R] >>",
        "<< /Type /StructElem /S /Document /P 6 0 R /K [8 0 R 10 0 R 11 0 R] >>",
        "<< /Type /StructElem /S /P /P 7 0 R /Pg 3 0 R /K [0 9 0 R] >>",
        "<< /Type /StructElem /S /Link /P 8 0 R /Pg 3 0 R /K [1 << /Type /OBJR /Obj 12 0 R /Pg 3 0 R >>] >>",
        "<< /Type /StructElem /S /H2 /P 7 0 R /Pg 3 0 R /K [2] >>",
        "<< /Type /StructElem /S /Note /P 7 0 R /Pg 3 0 R /K [3] >>",
        "<< /Type /Annot /Subtype /Link /Rect [90 700 100 714] /Dest [3 0 R /XYZ 72 100 null] >>",
    ]
    .into_iter()
    .map(|s| s.as_bytes().to_vec())
    .collect();
    let pdf = classic_pdf(&objs, "/Root 1 0 R");
    let (parsed, ctx) = read(&pdf);
    assert!(ctx.diagnostics().is_empty(), "{:?}", ctx.diagnostics());
    let mut targets = Vec::new();
    for block in &parsed.blocks {
        if let Block::Para(inlines) = block {
            for inline in inlines {
                if let Inline::Link(link) = inline {
                    targets.push(link.2.url.as_str().to_owned());
                }
            }
        }
    }
    assert!(
        targets.iter().any(|t| t == "#fn1"),
        "explicit link to footnote y=100 must prefer exact #fn1 over nearby heading at y=120; got: {targets:?}"
    );
}

#[test]
fn tagged_margin_page_number_on_image_only_page_still_triggers_ocr_warning() {
    // A tagged image-only scanned page whose only tagged text is a margin page number `1`
    // at y=36 must still emit W_PDF_SCANNED_PAGE_NEEDS_OCR.
    let stream = "q 400 0 0 500 100 150 cm /Im1 Do Q\n/P << /MCID 0 >> BDC BT /F1 9 Tf 300 36 Td (1) Tj ET EMC\n";
    let stream_obj = format!(
        "<< /Length {} >>\nstream\n{stream}\nendstream",
        stream.len()
    );
    let objs: Vec<Vec<u8>> = [
        "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 7 0 R /MarkInfo << /Marked true >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> /XObject << /Im1 6 0 R >> >> /Contents 4 0 R >>",
        &stream_obj,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Length 1 >>\nstream\n\x00\nendstream",
        "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [8 0 R] >>",
        "<< /Type /StructElem /S /P /P 7 0 R /Pg 3 0 R /K [0] >>",
    ]
    .into_iter()
    .map(|s| s.as_bytes().to_vec())
    .collect();
    let pdf = classic_pdf(&objs, "/Root 1 0 R");
    let (_parsed, ctx) = read(&pdf);
    assert!(
        ctx.diagnostics()
            .iter()
            .any(|d| d.code == weavon_pdf::SCANNED_PAGE_DIAGNOSTIC_CODE),
        "tagged image-only page with only a margin page number must fire W_PDF_SCANNED_PAGE_NEEDS_OCR: {:?}",
        ctx.diagnostics()
    );
}

#[test]
fn note_collector_does_not_steal_heading_named_destination() {
    // Heading at y=120 owns named destination sec-intro and a nearby Note sits at y=100.
    // The Note must not steal sec-intro from the heading.
    let stream = "\
        /P << /MCID 0 >> BDC BT /F1 11 Tf 72 700 Td (See ) Tj ET EMC\n\
        /Link << /MCID 1 >> BDC BT /F1 11 Tf 96 700 Td (Intro) Tj ET EMC\n\
        /Link << /MCID 2 >> BDC BT /F1 8 Tf 130 704 Td (1) Tj ET EMC\n\
        /H2 << /MCID 3 >> BDC BT /F1 14 Tf 72 120 Td (Intro) Tj ET EMC\n\
        /Note << /MCID 4 >> BDC BT /F1 9 Tf 72 100 Td (1 Footnote body.) Tj ET EMC\n";
    let stream_obj = format!(
        "<< /Length {} >>\nstream\n{stream}\nendstream",
        stream.len()
    );
    let objs: Vec<Vec<u8>> = [
        "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 6 0 R /Dests << /sec-intro [3 0 R /XYZ 72 120 null] >> /MarkInfo << /Marked true >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R /Annots [13 0 R 14 0 R] >>",
        &stream_obj,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [7 0 R] >>",
        "<< /Type /StructElem /S /Document /P 6 0 R /K [8 0 R 11 0 R 12 0 R] >>",
        "<< /Type /StructElem /S /P /P 7 0 R /Pg 3 0 R /K [0 9 0 R 10 0 R] >>",
        "<< /Type /StructElem /S /Link /P 8 0 R /Pg 3 0 R /K [1 << /Type /OBJR /Obj 13 0 R /Pg 3 0 R >>] >>",
        "<< /Type /StructElem /S /Link /P 8 0 R /Pg 3 0 R /K [2 << /Type /OBJR /Obj 14 0 R /Pg 3 0 R >>] >>",
        "<< /Type /StructElem /S /H2 /P 7 0 R /Pg 3 0 R /K [3] >>",
        "<< /Type /StructElem /S /Note /P 7 0 R /Pg 3 0 R /K [4] >>",
        "<< /Type /Annot /Subtype /Link /Rect [94 698 126 712] /Dest /sec-intro >>",
        "<< /Type /Annot /Subtype /Link /Rect [128 700 138 714] /Dest [3 0 R /XYZ 72 100 null] >>",
    ]
    .into_iter()
    .map(|s| s.as_bytes().to_vec())
    .collect();
    let pdf = classic_pdf(&objs, "/Root 1 0 R");
    let (parsed, ctx) = read(&pdf);
    assert!(ctx.diagnostics().is_empty(), "{:?}", ctx.diagnostics());

    let mut heading_ids = Vec::new();
    let mut div_ids = Vec::new();
    let mut link_urls = Vec::new();
    for block in &parsed.blocks {
        match block {
            Block::Header(h) => heading_ids.push(h.1.id.as_str().to_owned()),
            Block::Div(d) => div_ids.push(d.0.id.as_str().to_owned()),
            Block::Para(inlines) => {
                for inl in inlines {
                    if let Inline::Link(l) = inl {
                        link_urls.push(l.2.url.as_str().to_owned());
                    }
                }
            }
            _ => {}
        }
    }
    assert!(
        heading_ids.iter().any(|id| id == "sec-intro"),
        "heading must keep sec-intro id; got {heading_ids:?}"
    );
    assert!(
        !div_ids.iter().any(|id| id == "sec-intro"),
        "note div must not steal sec-intro from heading; got {div_ids:?}"
    );
    assert!(
        div_ids.iter().any(|id| id == "fn1"),
        "note div must receive its own fn1 id; got {div_ids:?}"
    );
    assert!(
        link_urls.iter().any(|u| u == "#sec-intro") && link_urls.iter().any(|u| u == "#fn1"),
        "expected both #sec-intro and #fn1 links; got {link_urls:?}"
    );
}

#[test]
fn multi_run_tagged_footer_on_image_only_page_triggers_ocr_warning() {
    // A tagged image-only scanned page with a multi-run footer "Page" + "1" at y=36
    // must still emit W_PDF_SCANNED_PAGE_NEEDS_OCR.
    for (stream, kids) in [
        (
            "q 400 0 0 500 100 150 cm /Im1 Do Q\n/P << /MCID 0 >> BDC BT /F1 9 Tf 280 36 Td (Page) Tj ET BT /F1 9 Tf 308 36 Td (1) Tj ET EMC\n",
            "<< /Type /StructElem /S /P /P 7 0 R /Pg 3 0 R /K [0] >>",
        ),
        (
            "q 400 0 0 500 100 150 cm /Im1 Do Q\n/P << /MCID 0 >> BDC BT /F1 9 Tf 280 36 Td (Page) Tj ET EMC\n/P << /MCID 1 >> BDC BT /F1 9 Tf 308 36 Td (1) Tj ET EMC\n",
            "<< /Type /StructElem /S /Div /P 7 0 R /K [<< /Type /StructElem /S /P /P 8 0 R /Pg 3 0 R /K [0] >> << /Type /StructElem /S /P /P 8 0 R /Pg 3 0 R /K [1] >>] >>",
        ),
    ] {
        let stream_obj = format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        );
        let objs: Vec<Vec<u8>> = [
            "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 7 0 R /MarkInfo << /Marked true >> >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> /XObject << /Im1 6 0 R >> >> /Contents 4 0 R >>",
            &stream_obj,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Length 1 >>\nstream\n\x00\nendstream",
            "<< /Type /StructTreeRoot /ParentTree << /Nums [] >> /K [8 0 R] >>",
            kids,
        ]
        .into_iter()
        .map(|s| s.as_bytes().to_vec())
        .collect();
        let pdf = classic_pdf(&objs, "/Root 1 0 R");
        let (_parsed, ctx) = read(&pdf);
        assert!(
            ctx.diagnostics()
                .iter()
                .any(|d| d.code == weavon_pdf::SCANNED_PAGE_DIAGNOSTIC_CODE),
            "multi-run tagged Page + 1 footer on scanned page must fire W_PDF_SCANNED_PAGE_NEEDS_OCR: {:?}",
            ctx.diagnostics()
        );
    }
}

#[test]
fn dehyphenation_preserves_anti_inflammatory_and_user_owned_compounds() {
    let content = "\
        BT /F1 11 Tf 72 700 Td (Take anti-) Tj ET\n\
        BT /F1 11 Tf 72 684 Td (inflammatory care and user-) Tj ET\n\
        BT /F1 11 Tf 72 668 Td (owned tools with anti-) Tj ET\n\
        BT /F1 11 Tf 72 652 Td (dote and user-) Tj ET\n\
        BT /F1 11 Tf 72 636 Td (name entries.) Tj ET\n";
    let (parsed, ctx) = read(&layout_pages_pdf(&[content.to_owned()]));
    assert!(ctx.diagnostics().is_empty(), "{:?}", ctx.diagnostics());
    let flat = weavon_core::shared::stringify_blocks(&parsed.blocks);
    assert!(
        flat.contains("anti-inflammatory"),
        "anti-inflammatory must preserve its hyphen; got {flat:?}"
    );
    assert!(
        flat.contains("user-owned"),
        "user-owned must preserve its hyphen; got {flat:?}"
    );
    assert!(
        flat.contains("antidote"),
        "anti- + dote must still rejoin into antidote; got {flat:?}"
    );
    assert!(
        flat.contains("username"),
        "user- + name must still rejoin into username; got {flat:?}"
    );
}

#[test]
fn round_trip_preserves_mixed_rtl_and_ltr_logical_order() {
    let round_trip =
        |lang: Option<&str>, dir: Option<&str>, text: &str, untagged: bool| -> String {
            let mut meta = Meta::default();
            if let Some(l) = lang {
                meta.0
                    .insert("lang".into(), MetaValue::MetaString(l.into()));
            }
            if let Some(d) = dir {
                meta.0.insert("dir".into(), MetaValue::MetaString(d.into()));
            }
            let doc = Pandoc {
                meta,
                blocks: vec![Block::Para(words(text))],
            };
            let opts = EmbeddedPdfOptions {
                standards: if untagged { Some(Vec::new()) } else { None },
                ..EmbeddedPdfOptions::default()
            };
            let mut ctx = Context::pure();
            let pdf = write_embedded_pdf(&doc, &opts, &mut ctx).unwrap();
            let (parsed, _) = read(&pdf);
            weavon_core::shared::stringify_blocks(&parsed.blocks).into_string()
        };

    // 1. Exact repro: Hebrew + number + English with `lang: he` & `dir: rtl` (tagged & untagged).
    assert_eq!(
        round_trip(Some("he"), Some("rtl"), "עברית 42 English", false),
        "עברית 42 English"
    );
    assert_eq!(
        round_trip(Some("he"), Some("rtl"), "עברית 42 English", true),
        "עברית 42 English"
    );
    // 2. Auto-detected RTL paragraph without explicit frontmatter.
    assert_eq!(
        round_trip(None, None, "עברית 42 English", false),
        "עברית 42 English"
    );
    // 3. RTL sentence with multi-word English phrase keeps English words forward.
    assert_eq!(
        round_trip(Some("he"), Some("rtl"), "עברית Hello world", false),
        "עברית Hello world"
    );
    // 4. Pure Hebrew, pure English, and LTR sentence with embedded Hebrew word.
    assert_eq!(
        round_trip(Some("he"), Some("rtl"), "שלום עולם", false),
        "שלום עולם"
    );
    assert_eq!(
        round_trip(Some("en"), None, "Hello 42 world", false),
        "Hello 42 world"
    );
    assert_eq!(
        round_trip(Some("en"), None, "Hello עברית world", false),
        "Hello עברית world"
    );

    // 4b. Explicit `dir=ltr` block inside an RTL document (`lang: he`) keeps LTR order.
    {
        let mut meta = Meta::default();
        meta.0
            .insert("lang".into(), MetaValue::MetaString("he".into()));
        let ltr_div = Block::div(
            Attr::new("", Vec::new(), vec![("dir".into(), "ltr".into())]),
            vec![Block::Para(words("English שלום"))],
        );
        let doc = Pandoc {
            meta,
            blocks: vec![ltr_div],
        };
        let mut ctx = Context::pure();
        let pdf = write_embedded_pdf(&doc, &EmbeddedPdfOptions::default(), &mut ctx).unwrap();
        let (parsed, _) = read(&pdf);
        assert_eq!(
            weavon_core::shared::stringify_blocks(&parsed.blocks).as_str(),
            "English שלום"
        );
    }

    // 4c. Left-aligned RTL paragraph (`lang: he`, `dir: rtl`, `p { text-align: left }`)
    // preserves logical order (`English שלום`) via structure `/WritingMode /RlTb`.
    {
        let mut meta = Meta::default();
        meta.0
            .insert("lang".into(), MetaValue::MetaString("he".into()));
        meta.0
            .insert("dir".into(), MetaValue::MetaString("rtl".into()));
        let doc = Pandoc {
            meta,
            blocks: vec![Block::Para(words("English שלום"))],
        };
        let opts = EmbeddedPdfOptions {
            css: Some("p { text-align: left; }".into()),
            ..EmbeddedPdfOptions::default()
        };
        let mut ctx = Context::pure();
        let pdf = write_embedded_pdf(&doc, &opts, &mut ctx).unwrap();
        let (parsed, _) = read(&pdf);
        assert_eq!(
            weavon_core::shared::stringify_blocks(&parsed.blocks).as_str(),
            "English שלום"
        );
    }

    // 5. Synthetic untagged PDF with out-of-order visual runs on an RTL mixed line
    // (`English`, `42`, `עברית`) verifies `reader/layout.rs` span reordering too.
    let to_unicode = b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
        1 begincodespacerange <0001> <0020> endcodespacerange \
        12 beginbfchar \
        <0001> <05E2> \
        <0002> <05D1> \
        <0003> <05E8> \
        <0004> <05D9> \
        <0005> <05EA> \
        <0006> <0034> \
        <0007> <0032> \
        <0008> <0045> \
        <0009> <006E> \
        <000A> <0067> \
        <000B> <006C> \
        <000C> <0069> \
        endbfchar endcmap CMapName currentdict /CMap defineresource pop end end";
    // Visual left-to-right x coordinates on right side of page:
    // "Engli" at x=450, "42" at x=495, "תירבע" at x=515.
    // Emit "תירבע" first, then an unrelated line below, then "Engli" and "42",
    // so content-stream grouping cannot merge them and layout.rs must reorder the line.
    let stream_body = b"\
        BT /F1 11 Tf 515 700 Td <00050004000300020001> Tj ET\n\
        BT /F1 11 Tf 72 640 Td <00080009> Tj ET\n\
        BT /F1 11 Tf 450 700 Td <00080009000A000B000C> Tj ET\n\
        BT /F1 11 Tf 495 700 Td <00060007> Tj ET";
    let objects = vec![
        b"<< /Type /Catalog /Lang (he) /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 612 792] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 4 0 R >> >> /Contents 7 0 R >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type0 /BaseFont /ABCDEF+TestRTL /Encoding /Identity-H /DescendantFonts [5 0 R] /ToUnicode 6 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /ABCDEF+TestRTL /DW 500 >>".to_vec(),
        stream("", to_unicode),
        stream("", stream_body),
    ];
    let (split_doc, _) = read(&classic_pdf(&objects, "/Root 1 0 R"));
    let first_para = weavon_core::shared::stringify_blocks(&split_doc.blocks[..1]);
    assert_eq!(
        first_para.trim(),
        "עברית 42 Engli",
        "out-of-order visual runs reassembled by layout.rs must preserve RTL logical order: {:?}",
        split_doc.blocks
    );
}
