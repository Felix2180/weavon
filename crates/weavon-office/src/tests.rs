#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::thread;

use weavon_archive::opc::{parse_relationships, resolve_target};
use weavon_archive::xml::{XmlDoc, XmlLimits, XmlOptions, parse};
use weavon_archive::zip::{Archive, ArchiveLimits, ArchiveWriter};
use weavon_ast::{
    Attr, Block, Cell, Inline, ListAttributes, MathType, MetaValue, Pandoc, Row, TableHead, Target,
};
use weavon_core::{
    Context, HighlightMethod, Limits, LogMessage, PureHost, ReaderOptions, Result, WriterOptions,
};

use crate::package::{A, P, R, RELS};

const S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

fn zipped(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ArchiveWriter::new();
    for (name, data) in parts {
        zip.write_deflated(name, data.as_bytes()).unwrap();
    }
    zip.finish().unwrap()
}

fn xlsx(cells: &str, strings: &str, target: &str) -> Vec<u8> {
    zipped(&[
        (
            "_rels/.rels",
            &format!(
                r#"<Relationships xmlns="{RELS}"><Relationship Id="rId1" Type="{R}/officeDocument" Target="xl/workbook.xml" /></Relationships>"#
            ),
        ),
        (
            "xl/workbook.xml",
            &format!(
                r#"<workbook xmlns="{S}" xmlns:r="{R}"><sheets><sheet name="Data Set" r:id="rId1" /></sheets></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            &format!(
                r#"<Relationships xmlns="{RELS}"><Relationship Id="rId1" Type="{R}/worksheet" Target="{target}" /><Relationship Id="rId2" Type="{R}/sharedStrings" Target="sharedStrings.xml" /><Relationship Id="rId3" Type="{R}/styles" Target="styles.xml" /></Relationships>"#
            ),
        ),
        (
            "xl/worksheets/sheet.xml",
            &format!(
                r#"<worksheet xmlns="{S}"><sheetData><row>{cells}</row></sheetData></worksheet>"#
            ),
        ),
        (
            "xl/sharedStrings.xml",
            &format!(r#"<sst xmlns="{S}">{strings}</sst>"#),
        ),
        (
            "xl/styles.xml",
            &format!(
                r#"<styleSheet xmlns="{S}"><fonts><font><b val="0" /><i /></font></fonts><cellXfs><xf fontId="4" /></cellXfs></styleSheet>"#
            ),
        ),
    ])
}

fn read(format: &str, bytes: &[u8], context: &mut Context) -> Result<Pandoc> {
    let weavon_core::Reader::Binary(reader) = crate::reader(format).unwrap() else {
        panic!("binary reader")
    };
    let mut options = ReaderOptions::default();
    options.native_features = context.compat_mode().is_native();
    reader.read(bytes, &options, context)
}

fn write(doc: &Pandoc, options: &WriterOptions, context: &mut Context) -> Result<Vec<u8>> {
    let weavon_core::Writer::Binary(writer) = crate::writer("pptx").unwrap() else {
        panic!("binary writer")
    };
    let mut options = options.clone();
    options.native_features = context.compat_mode().is_native();
    writer.write(doc, &options, context)
}

fn on_small_stack(run: impl FnOnce() + Send + 'static) {
    thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}

fn header(level: i64, text: &str) -> Block {
    Block::header(
        level,
        Attr::new(text, vec![], vec![]),
        vec![Inline::Str(text.into())],
    )
}

fn para(text: &str) -> Block {
    Block::Para(vec![Inline::Str(text.into())])
}

fn untitled_slide_heading() -> Block {
    Block::header(
        2,
        Attr::new("slide-1", vec![], vec![]),
        vec![Inline::Str("Slide 1".into())],
    )
}

#[test]
fn xlsx_reads_serials_sparse_cells_and_fonts() {
    let bytes = xlsx(
        r#"<c r="C3" t="s"><v>0</v></c><c r="D3" s="0"><v>43363</v></c><c r="D4"><v>35287</v></c><c r="E6" />"#,
        "<si><r><t>00</t></r><r><t>1</t></r></si>",
        "worksheets/sheet.xml",
    );
    let doc = read("xlsx", &bytes, &mut Context::pure()).unwrap();
    assert_eq!(
        doc.blocks[0],
        Block::header(
            2,
            Attr::new("sheet-1", vec![], vec![]),
            vec![
                Inline::Str("Data".into()),
                Inline::Space,
                Inline::Str("Set".into())
            ]
        )
    );
    let Block::Table(table) = &doc.blocks[1] else {
        panic!("table")
    };
    assert_eq!(table.col_specs.len(), 3);
    assert_eq!(table.bodies[0].body.len(), 1);
    assert_eq!(
        table.head.rows[0].cells[0].content,
        [Block::Plain(vec![
            Inline::Str("00".into()),
            Inline::Space,
            Inline::Str("1".into())
        ])]
    );
    assert_eq!(
        table.head.rows[0].cells[1].content,
        [Block::Plain(vec![Inline::Emph(vec![Inline::Strong(
            vec![Inline::Str("43363.0".into())]
        )])])]
    );
    assert_eq!(
        table.bodies[0].body[0].cells[1].content,
        [Block::Plain(vec![Inline::Str("35287.0".into())])]
    );
    assert_eq!(
        table.bodies[0].body[0].cells[2].content,
        [Block::Plain(vec![])]
    );
}

#[test]
fn xlsx_preserves_absolute_target_error() {
    let bytes = xlsx("", "", "/xl/worksheets/sheet.xml");
    let error = read("xlsx", &bytes, &mut Context::pure()).unwrap_err();
    assert_eq!(error.exit_code(), 64);
    assert!(
        error
            .to_string()
            .contains("Entry not found: xl//xl/worksheets/sheet.xml")
    );
}

#[test]
fn xlsx_checks_full_extent_before_filling_gaps() {
    let bytes = xlsx(
        r#"<c r="A1"><v>1</v></c><c r="XFD1048576"><v>2</v></c>"#,
        "",
        "worksheets/sheet.xml",
    );
    let error = read("xlsx", &bytes, &mut Context::pure()).unwrap_err();
    assert!(error.to_string().contains("cell limit"));
}

#[test]
fn xlsx_charges_decoded_shared_string_for_each_reference() {
    let strings = format!("<si><t>{}</t></si>", "x".repeat(1024));
    let mut cells = String::new();
    for row in 1..=32 {
        write!(cells, r#"<c r="A{row}" t="s"><v>0</v></c>"#).unwrap();
    }
    let bytes = xlsx(&cells, &strings, "worksheets/sheet.xml");
    let mut context = Context::pure();
    context.limits.max_input_size = 8 * 1024;
    assert!(
        read("xlsx", &bytes, &mut context)
            .unwrap_err()
            .to_string()
            .contains("Shared strings exceed")
    );
}

#[test]
fn xlsx_on_two_mib_stack() {
    on_small_stack(|| {
        let mut context = Context::pure();
        context.limits = Limits::restricted();
        context.limits.max_nesting_depth = 2100;
        let deep = |depth| {
            format!(
                "<si>{}<t>ignored</t>{}</si>",
                "<x>".repeat(depth),
                "</x>".repeat(depth)
            )
        };
        let cells = r#"<c r="A1" t="s"><v>0</v></c>"#;
        let doc = read(
            "xlsx",
            &xlsx(cells, &deep(2000), "worksheets/sheet.xml"),
            &mut context,
        )
        .unwrap();
        assert_eq!(doc.blocks.len(), 2);
        drop(doc);
        assert!(
            read(
                "xlsx",
                &xlsx(cells, &deep(2100), "worksheets/sheet.xml"),
                &mut context
            )
            .is_err()
        );
    });
}

#[test]
fn pptx_reader_on_two_mib_stack() {
    on_small_stack(|| {
        let mut context = Context::pure();
        context.limits.max_nesting_depth = 2100;
        let make = |depth| {
            zipped(&[
                (
                    "ppt/presentation.xml",
                    &format!(
                        r#"<p:presentation xmlns:p="{P}" xmlns:r="{R}"><p:sldIdLst><p:sldId r:id="slide" /></p:sldIdLst></p:presentation>"#
                    ),
                ),
                (
                    "ppt/_rels/presentation.xml.rels",
                    &format!(
                        r#"<Relationships xmlns="{RELS}"><Relationship Id="slide" Type="{R}/slide" Target="slides/custom.xml" /></Relationships>"#
                    ),
                ),
                (
                    "ppt/slides/custom.xml",
                    &format!(
                        r#"<p:sld xmlns:p="{P}" xmlns:a="{A}"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>OK</a:t></a:r></a:p></p:txBody></p:sp>{}{}</p:spTree></p:cSld></p:sld>"#,
                        "<p:grpSp>".repeat(depth),
                        "</p:grpSp>".repeat(depth)
                    ),
                ),
            ])
        };
        let doc = read("pptx", &make(2000), &mut context).unwrap();
        assert_eq!(doc.blocks, [untitled_slide_heading(), para("OK")]);
        drop(doc);
        assert!(read("pptx", &make(2100), &mut context).is_err());
    });
}

#[test]
fn pptx_writer_on_two_mib_stack() {
    on_small_stack(|| {
        let mut context = Context::pure();
        context.limits.max_nesting_depth = 180;
        let mut inline = Inline::Str("deep".into());
        for _ in 0..150 {
            inline = Inline::Emph(vec![inline]);
        }
        let doc = Pandoc {
            blocks: vec![Block::Para(vec![inline])],
            ..Pandoc::default()
        };
        let options = WriterOptions::default();
        let bytes = write(&doc, &options, &mut context).unwrap();
        assert_eq!(
            read("pptx", &bytes, &mut context).unwrap().blocks,
            [untitled_slide_heading(), para("deep")]
        );
        context.limits.max_nesting_depth = 150;
        assert!(
            write(&doc, &options, &mut context)
                .unwrap_err()
                .to_string()
                .contains("nested deeper")
        );
        drop(doc);
        context.limits.max_nesting_depth = Limits::default().max_nesting_depth;
        let mut block = para("deep block");
        for depth in 0..context.limits.max_nesting_depth - 1 {
            block = match depth % 3 {
                0 => Block::div(Attr::default(), vec![block]),
                1 => Block::BlockQuote(vec![block]),
                _ => Block::BulletList(vec![vec![block]]),
            };
        }
        let mut doc = Pandoc {
            blocks: vec![block],
            ..Pandoc::default()
        };
        let bytes = write(&doc, &options, &mut context).unwrap();
        assert_eq!(
            read("pptx", &bytes, &mut context).unwrap().blocks,
            [untitled_slide_heading(), para("deep block")]
        );
        doc.blocks = vec![Block::BlockQuote(std::mem::take(&mut doc.blocks))];
        assert!(
            write(&doc, &options, &mut context)
                .unwrap_err()
                .to_string()
                .contains("nested deeper")
        );
    });
}

#[test]
fn pptx_uses_shared_slide_level_for_nested_heading() {
    let doc = Pandoc {
        blocks: vec![
            header(4, "A"),
            Block::div(Attr::default(), vec![header(2, "B"), para("q")]),
        ],
        ..Pandoc::default()
    };
    let mut context = Context::pure();
    let bytes = write(&doc, &WriterOptions::default(), &mut context).unwrap();
    let round_trip = read("pptx", &bytes, &mut context).unwrap();
    assert_eq!(
        round_trip.blocks,
        [
            Block::header(
                2,
                Attr::new("slide-1", vec![], vec![]),
                vec![Inline::Str("A".into())]
            ),
            para("B"),
            para("q")
        ]
    );
}

#[test]
fn pptx_packages_math_links_notes_images_and_animation() {
    let image = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB";
    let doc = Pandoc {
        blocks: vec![
            header(2, "first"),
            Block::Para(vec![
                Inline::Math(MathType::DisplayMath, "x^2".into()),
                Inline::link(
                    Attr::default(),
                    vec![Inline::Str("next".into())],
                    Target::new("#second", ""),
                ),
                Inline::Note(vec![para("Endnote")]),
            ]),
            Block::BulletList(vec![vec![para("One")], vec![para("Two")]]),
            Block::div(
                Attr::new("", vec!["notes".into()], vec![]),
                vec![para("Speaker one")],
            ),
            Block::div(
                Attr::new("", vec!["notes".into()], vec![]),
                vec![para("Speaker two")],
            ),
            header(2, "second"),
            Block::Para(vec![Inline::image(
                Attr::default(),
                vec![],
                Target::new(image, ""),
            )]),
            Block::Para(vec![Inline::image(
                Attr::default(),
                vec![],
                Target::new(image, ""),
            )]),
        ],
        ..Pandoc::default()
    };
    let mut options = WriterOptions::default();
    options.incremental = true;
    options.table_of_contents = true;
    let host = PureHost {
        environment: BTreeMap::from([("SOURCE_DATE_EPOCH".into(), "1700000000".into())]),
        ..PureHost::default()
    };
    let mut context = Context::new(Box::new(host));
    let bytes = write(&doc, &options, &mut context).unwrap();
    assert_eq!(bytes, write(&doc, &options, &mut context).unwrap());
    let mut archive = Archive::open(&bytes, ArchiveLimits::from_limits(&context.limits)).unwrap();
    let names: HashSet<_> = archive
        .entry_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        names
            .iter()
            .filter(|name| name.starts_with("ppt/media/"))
            .count(),
        1
    );
    assert_eq!(
        names
            .iter()
            .filter(|name| name.starts_with("ppt/slideLayouts/slideLayout"))
            .count(),
        7
    );
    assert_eq!(
        names
            .iter()
            .filter(|name| name.starts_with("ppt/slides/slide"))
            .count(),
        4
    );
    for path in names.iter().filter(|name| name.ends_with(".rels")) {
        let data = archive.read(path).unwrap().unwrap();
        let doc = parse(
            std::str::from_utf8(&data).unwrap(),
            &XmlLimits::default(),
            XmlOptions::default(),
        )
        .unwrap();
        let (base, file) = path.rsplit_once("_rels/").unwrap();
        let owner = format!("{base}{}", file.strip_suffix(".rels").unwrap());
        for rel in parse_relationships(&doc)
            .into_iter()
            .filter(|rel| !rel.external)
        {
            let target = resolve_target(&owner, &rel.target).unwrap();
            assert!(names.contains(&target), "{owner}: {target}");
        }
    }
    let get = |archive: &mut Archive<'_>, path| {
        String::from_utf8(archive.read(path).unwrap().unwrap()).unwrap()
    };
    let slide = get(&mut archive, "ppt/slides/slide2.xml");
    let slide_xml = parse(&slide, &XmlLimits::default(), XmlOptions::default()).unwrap();
    let mc = "http://schemas.openxmlformats.org/markup-compatibility/2006";
    let a14 = "http://schemas.microsoft.com/office/drawing/2010/main";
    let m = "http://schemas.openxmlformats.org/officeDocument/2006/math";
    let alternate = slide_xml
        .root
        .child(P, "cSld")
        .unwrap()
        .child(P, "spTree")
        .unwrap()
        .child(mc, "AlternateContent")
        .unwrap();
    let choice = alternate.child(mc, "Choice").unwrap();
    assert_eq!(choice.attr_unqualified("Requires"), Some("a14"));
    let body = choice.child(P, "sp").unwrap().child(P, "txBody").unwrap();
    let math = body
        .children_ns(A, "p")
        .next()
        .unwrap()
        .child(a14, "m")
        .unwrap();
    let alignment = math
        .child(m, "oMathPara")
        .unwrap()
        .child(m, "oMathParaPr")
        .unwrap()
        .child(m, "jc")
        .unwrap();
    assert_eq!(alignment.attr(m, "val"), Some("center"));
    assert!(slide.contains("<p:pRg st=\"1\" end=\"1\""));
    let timing = slide_xml.root.child(P, "timing").unwrap();
    fn child_timing(node: &weavon_archive::xml::XmlElement) -> &weavon_archive::xml::XmlElement {
        node.child(P, "par")
            .unwrap()
            .child(P, "cTn")
            .unwrap()
            .child(P, "childTnLst")
            .unwrap()
    }
    let seq = child_timing(timing.child(P, "tnLst").unwrap());
    let seq = seq.child(P, "seq").unwrap();
    let events = seq.child(P, "cTn").unwrap().child(P, "childTnLst").unwrap();
    let event = child_timing(events);
    let click = child_timing(event);
    let effect = click.child(P, "par").unwrap().child(P, "cTn").unwrap();
    assert_eq!(effect.attr_unqualified("nodeType"), Some("clickEffect"));
    assert_eq!(effect.attr_unqualified("grpId"), Some("0"));
    assert!(
        effect
            .child(P, "childTnLst")
            .unwrap()
            .child(P, "set")
            .is_some()
    );
    for (condition, event) in [("prevCondLst", "onPrev"), ("nextCondLst", "onNext")] {
        let condition = seq.child(P, condition).unwrap().child(P, "cond").unwrap();
        assert_eq!(condition.attr_unqualified("evt"), Some(event));
        assert!(
            condition
                .child(P, "tgtEl")
                .unwrap()
                .child(P, "sldTgt")
                .is_some()
        );
    }
    let build = timing.child(P, "bldLst").unwrap().child(P, "bldP").unwrap();
    assert_eq!(build.attr_unqualified("build"), Some("p"));
    assert_eq!(build.attr_unqualified("uiExpand"), Some("1"));
    let toc = "ppt/slides/slide1.xml";
    let toc_xml = part(&mut archive, toc);
    let toc_body = toc_xml
        .root
        .child(P, "cSld")
        .unwrap()
        .child(P, "spTree")
        .unwrap()
        .children_ns(P, "sp")
        .nth(1)
        .unwrap()
        .child(P, "txBody")
        .unwrap();
    let notes = toc_body
        .children_ns(A, "p")
        .last()
        .unwrap()
        .child(A, "r")
        .unwrap();
    assert_eq!(notes.child(A, "t").unwrap().text(), "Notes");
    let link = notes
        .child(A, "rPr")
        .unwrap()
        .child(A, "hlinkClick")
        .unwrap();
    let rels = part(&mut archive, "ppt/slides/_rels/slide1.xml.rels");
    let rel = parse_relationships(&rels)
        .into_iter()
        .find(|rel| Some(rel.id.as_str()) == link.attr(R, "id"))
        .unwrap();
    assert_eq!(
        resolve_target(toc, &rel.target).as_deref(),
        Some("ppt/slides/slide4.xml")
    );
    let notes = get(&mut archive, "ppt/notesSlides/notesSlide1.xml");
    assert!(notes.find("Speaker one").unwrap() < notes.find("Speaker two").unwrap());
    assert!(get(&mut archive, "ppt/slides/slide4.xml").contains("1. Endnote"));
    assert!(get(&mut archive, "docProps/core.xml").contains("2023-11-14T22:13:20Z"));
    let round_trip = read("pptx", &bytes, &mut context).unwrap();
    assert_eq!(context.media.len(), 1);
    assert!(round_trip.blocks.contains(&para("1. Endnote")));
}

#[test]
fn pptx_reference_lookup_prefers_explicit_resource() {
    let mut doc = Pandoc::default();
    doc.meta
        .insert("title", MetaValue::MetaString("Title".into()));
    let mut options = WriterOptions::default();
    let reference = write(&doc, &options, &mut Context::pure()).unwrap();
    let host = PureHost {
        files: BTreeMap::from([
            ("assets/example.pptx".into(), reference),
            ("data/reference.pptx".into(), b"invalid reference".to_vec()),
        ]),
        ..PureHost::default()
    };
    let mut context = Context::new(Box::new(host));
    context.state.user_data_dir = Some("data".into());
    context.state.resource_path = vec!["assets".into()];
    assert!(write(&doc, &options, &mut context).is_err());
    options.reference_doc = Some("example.pptx".into());
    let bytes = write(&doc, &options, &mut context).unwrap();
    let result = read("pptx", &bytes, &mut context).unwrap();
    assert_eq!(result.blocks.len(), 1);
}

#[test]
fn pptx_reference_skips_unsafe_zip_entries() {
    let mut doc = Pandoc::default();
    doc.blocks.push(para("Slide body"));
    let mut options = WriterOptions::default();
    let original = write(&doc, &options, &mut Context::pure()).unwrap();
    let limits = ArchiveLimits::from_limits(&Limits::default());
    let mut archive = Archive::open(&original, limits).unwrap();
    let mut reference = ArchiveWriter::new();
    for name in archive
        .entry_names()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>()
    {
        let bytes = archive.read(&name).unwrap().unwrap();
        reference.write_stored(&name, &bytes).unwrap();
    }
    let unsafe_names = [
        "../outside.txt",
        "/absolute.txt",
        "C:drive.txt",
        "ppt//bad.txt",
    ];
    for name in unsafe_names {
        reference.write_stored(name, b"unsafe").unwrap();
    }
    reference.write_stored("custom/safe.txt", b"safe").unwrap();
    let host = PureHost {
        files: BTreeMap::from([("reference.pptx".into(), reference.finish().unwrap())]),
        ..PureHost::default()
    };
    let mut context = Context::new(Box::new(host));
    options.reference_doc = Some("reference.pptx".into());
    let output = write(&doc, &options, &mut context).unwrap();
    let mut result = Archive::open(&output, limits).unwrap();
    assert_eq!(result.read("custom/safe.txt").unwrap().unwrap(), b"safe");
    for name in unsafe_names {
        assert!(!result.contains(name), "{name}");
    }
}

fn part(archive: &mut Archive<'_>, path: &str) -> XmlDoc {
    let bytes = archive.read(path).unwrap().unwrap();
    parse(
        std::str::from_utf8(&bytes).unwrap(),
        &XmlLimits::default(),
        XmlOptions::default(),
    )
    .unwrap()
}

#[test]
fn xlsx_accepts_dense_sheet_with_zero_padding_budget() {
    let mut cells = String::new();
    for row in 1..=450 {
        for col in 1..=450 {
            let (first, second) = ((col - 1) / 26, (col - 1) % 26);
            let second = char::from(b'A' + second as u8);
            let first = if first == 0 {
                String::new()
            } else {
                char::from(b'A' + (first - 1) as u8).to_string()
            };
            write!(cells, r#"<c r="{first}{second}{row}"><v>1</v></c>"#).unwrap();
        }
    }
    let bytes = xlsx(&cells, "", "worksheets/sheet.xml");
    let mut context = Context::pure();
    context.limits.max_table_cells = 0;
    let doc = read("xlsx", &bytes, &mut context).unwrap();
    let Block::Table(table) = &doc.blocks[1] else {
        panic!("table")
    };
    let rows = table.head.rows.iter().chain(&table.bodies[0].body);
    assert_eq!(rows.clone().count(), 450);
    assert!(rows.clone().all(|row| row.cells.len() == 450));
    assert_eq!(
        rows.last().unwrap().cells[449].content,
        [Block::Plain(vec![Inline::Str("1.0".into())])]
    );
}

#[test]
fn xlsx_trims_trailing_rows_without_visible_text() {
    let bytes = xlsx(
        concat!(
            r#"<c r="A1" /><c r="A2"><v>2</v></c><c r="B2" s="0" />"#,
            r#"<c r="A3" s="0" /><c r="A4" s="0" t="str"><v> </v></c>"#,
            r#"<c r="C5" t="str"><v> &#xA; </v></c>"#,
        ),
        "",
        "worksheets/sheet.xml",
    );
    let doc = read("xlsx", &bytes, &mut Context::pure()).unwrap();
    let Block::Table(table) = &doc.blocks[1] else {
        panic!("table")
    };
    assert_eq!(table.head.rows[0].cells[0].content, [Block::Plain(vec![])]);
    assert_eq!(table.col_specs.len(), 3);
    assert_eq!(table.bodies[0].body.len(), 1);
    assert_eq!(
        table.bodies[0].body[0].cells[1].content,
        [Block::Plain(vec![Inline::Emph(vec![Inline::Strong(
            vec![]
        )])])]
    );
}

#[test]
fn pptx_charges_only_generated_cells() {
    let mut table = weavon_ast::Table {
        head: TableHead {
            rows: vec![
                Row {
                    cells: vec![Cell::default(); 2],
                    ..Row::default()
                };
                2
            ],
            ..TableHead::default()
        },
        ..weavon_ast::Table::default()
    };
    let mut context = Context::pure();
    context.limits.max_table_cells = 0;
    let options = WriterOptions::default();
    let document = |table| Pandoc {
        blocks: vec![Block::Table(Box::new(table))],
        ..Pandoc::default()
    };
    let bytes = write(&document(table.clone()), &options, &mut context).unwrap();
    let doc = read("pptx", &bytes, &mut context).unwrap();
    let [Block::Header(..), Block::Table(dense)] = doc.blocks.as_slice() else {
        panic!("table")
    };
    assert_eq!(dense.head.rows[0].cells.len(), 2);
    assert_eq!(dense.bodies[0].body[0].cells.len(), 2);

    table.head.rows[0].cells = vec![Cell {
        col_span: 2,
        row_span: 2,
        ..Cell::default()
    }];
    table.head.rows[1].cells.truncate(1);
    let doc = document(table);
    context.limits.max_table_cells = 2;
    assert!(
        write(&doc, &options, &mut context)
            .unwrap_err()
            .to_string()
            .contains("cell limit")
    );
    context.limits.max_table_cells = 3;
    let bytes = write(&doc, &options, &mut context).unwrap();

    let mut pkg = Archive::open(&bytes, ArchiveLimits::from_limits(&context.limits)).unwrap();
    let mut output = ArchiveWriter::new();
    for name in pkg
        .entry_names()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>()
    {
        let mut bytes = pkg.read(&name).unwrap().unwrap();
        if name == "ppt/slides/slide1.xml" {
            let slide = std::str::from_utf8(&bytes).unwrap();
            let (before, after) = slide.split_once("<a:tc>").unwrap();
            let (_, after) = after.split_once("</a:tc>").unwrap();
            bytes = format!("{before}{after}").into_bytes();
        }
        output.write_deflated(&name, &bytes).unwrap();
    }
    let bytes = output.finish().unwrap();
    context.limits.max_table_cells = 0;
    assert!(
        read("pptx", &bytes, &mut context)
            .unwrap_err()
            .to_string()
            .contains("cell limit")
    );
    context.limits.max_table_cells = 1;
    assert!(read("pptx", &bytes, &mut context).is_ok());
}

#[test]
fn pptx_highlights_code_with_the_selected_style() {
    let doc = Pandoc {
        blocks: vec![Block::code_block(
            Attr::new("", vec!["python".into()], vec![]),
            "def f():\n    return 2".into(),
        )],
        ..Pandoc::default()
    };
    let mut options = WriterOptions::default();
    let slide = |options: &WriterOptions| {
        let mut context = Context::pure();
        let bytes = write(&doc, options, &mut context).unwrap();
        let mut archive =
            Archive::open(&bytes, ArchiveLimits::from_limits(&context.limits)).unwrap();
        String::from_utf8(archive.read("ppt/slides/slide1.xml").unwrap().unwrap()).unwrap()
    };
    let pygments = slide(&options);
    assert!(pygments.contains(r#"<a:pPr lvl="0" indent="0"><a:buNone />"#));
    assert!(pygments.contains(r#"<a:rPr b="1"><a:solidFill><a:srgbClr val="007020" /></a:solidFill><a:latin typeface="Courier" /></a:rPr><a:t>def</a:t>"#));
    assert!(pygments.contains("<a:br />"));
    options.highlight_method = HighlightMethod::Style("monochrome".into());
    assert_ne!(slide(&options), pygments);
    options.highlight_method = HighlightMethod::None;
    let plain = slide(&options);
    assert!(!plain.contains("srgbClr"));
    assert!(plain.contains("<a:t>def f():\n    return 2</a:t>"));
}

#[test]
fn pptx_master_styles_and_ordered_list_indents() {
    let doc = Pandoc {
        blocks: vec![Block::ordered_list(
            ListAttributes::default(),
            vec![vec![
                para("Outer"),
                Block::ordered_list(
                    ListAttributes {
                        start: 4,
                        ..ListAttributes::default()
                    },
                    vec![vec![para("Inner")]],
                ),
            ]],
        )],
        ..Pandoc::default()
    };
    let mut context = Context::pure();
    let bytes = write(&doc, &WriterOptions::default(), &mut context).unwrap();
    let mut pkg = Archive::open(&bytes, ArchiveLimits::from_limits(&context.limits)).unwrap();
    let master = part(&mut pkg, "ppt/slideMasters/slideMaster1.xml");
    let styles = master.root.child(P, "txStyles").unwrap();
    assert!(styles.child(P, "titleStyle").is_some());
    assert!(styles.child(P, "otherStyle").is_some());
    let body = styles.child(P, "bodyStyle").unwrap();
    for level in 1..=9 {
        let para = body.child(A, &format!("lvl{level}pPr")).unwrap();
        assert_eq!(
            para.attr_unqualified("marL")
                .unwrap()
                .parse::<usize>()
                .unwrap(),
            342_900 * level
        );
        assert_eq!(para.attr_unqualified("indent"), Some("-285750"));
        assert!(para.child(A, "buChar").is_some());
    }
    let main = "ppt/presentation.xml";
    let rels = parse_relationships(&part(&mut pkg, "ppt/_rels/presentation.xml.rels"));
    let types = part(&mut pkg, "[Content_Types].xml");
    for kind in ["presProps", "viewProps", "tableStyles"] {
        let rel = rels.iter().find(|rel| rel.kind.ends_with(kind)).unwrap();
        let path = resolve_target(main, &rel.target).unwrap();
        assert!(pkg.contains(&path));
        assert!(
            types
                .root
                .elements()
                .any(|node| node.attr_unqualified("PartName") == Some(&format!("/{path}")))
        );
    }
    let theme = part(&mut pkg, "ppt/theme/theme1.xml");
    assert_eq!(theme.root.attr_unqualified("name"), Some("Weavon"));
    let slide = String::from_utf8(pkg.read("ppt/slides/slide1.xml").unwrap().unwrap()).unwrap();
    assert!(slide.contains(
        r#"<a:pPr lvl="0" indent="-342900" marL="342900"><a:buAutoNum type="arabicPeriod" />"#
    ));
    assert!(slide.contains(r#"<a:pPr lvl="1" indent="-342900" marL="685800"><a:buAutoNum type="arabicPeriod" startAt="4" />"#));
}

#[test]
fn pptx_falls_back_to_the_missing_named_layout() {
    let mut context = Context::pure();
    let doc = Pandoc {
        blocks: vec![header(1, "Section"), header(2, "Content"), para("Text")],
        ..Pandoc::default()
    };
    let mut options = WriterOptions::default();
    options.slide_level = Some(2);
    let bytes = write(&doc, &options, &mut context).unwrap();
    let mut package = Archive::open(&bytes, ArchiveLimits::from_limits(&context.limits)).unwrap();
    let mut modified = ArchiveWriter::new();
    for name in package
        .entry_names()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>()
    {
        let bytes = package.read(&name).unwrap().unwrap();
        if name.starts_with("ppt/slideLayouts/slideLayout") {
            let xml = std::str::from_utf8(&bytes)
                .unwrap()
                .replace("Section Header", "Former Section Header");
            modified.write_deflated(&name, xml.as_bytes()).unwrap();
        } else {
            modified.write_deflated(&name, &bytes).unwrap();
        }
    }
    let host = PureHost {
        files: BTreeMap::from([
            ("ref.pptx".into(), modified.finish().unwrap()),
            ("bad.pptx".into(), b"invalid ZIP".to_vec()),
        ]),
        ..PureHost::default()
    };
    let mut context = Context::new(Box::new(host));
    options.reference_doc = Some("bad.pptx".into());
    let error = write(&doc, &options, &mut context).unwrap_err();
    assert_eq!(error.exit_code(), 64);
    assert_eq!(
        error.to_string(),
        "Could not parse reference-doc \"bad.pptx\": Did not find end of central directory signature"
    );
    options.reference_doc = Some("ref.pptx".into());
    let bytes = write(&doc, &options, &mut context).unwrap();
    assert!(
        matches!(context.log(), [LogMessage::PowerpointTemplateWarning(message)] if message == "Couldn't find layout named \"Section Header\" in provided reference doc. Falling back to the default included with pandoc.")
    );
    let mut package = Archive::open(&bytes, ArchiveLimits::from_limits(&context.limits)).unwrap();
    let slide = "ppt/slides/slide1.xml";
    let rels = parse_relationships(&part(&mut package, "ppt/slides/_rels/slide1.xml.rels"));
    let layout = resolve_target(slide, &rels[0].target).unwrap();
    let layout_xml = part(&mut package, &layout);
    assert_eq!(
        layout_xml
            .root
            .child(P, "cSld")
            .unwrap()
            .attr_unqualified("name"),
        Some("Section Header")
    );
    let rels = parse_relationships(&part(
        &mut package,
        &weavon_archive::opc::rels_part_for(&layout),
    ));
    let master = resolve_target(&layout, &rels[0].target).unwrap();
    assert!(
        part(&mut package, &master)
            .root
            .child(P, "txStyles")
            .is_some()
    );
    let rels = parse_relationships(&part(&mut package, "ppt/_rels/presentation.xml.rels"));
    assert!(rels.iter().any(
        |rel| resolve_target("ppt/presentation.xml", &rel.target).as_deref() == Some(&master)
    ));
}

#[test]
fn pptx_toc_handles_minimum_heading_level_and_keeps_column_notes() {
    let class = |name: &str| Attr::new("", vec![name.into()], vec![]);
    let doc = Pandoc {
        blocks: vec![
            header(i64::MIN, "Minimum level"),
            para("Before columns"),
            Block::div(
                class("columns"),
                vec![Block::div(
                    class("column"),
                    vec![
                        Block::div(class("notes"), vec![para("Column notes")]),
                        para("Column text"),
                    ],
                )],
            ),
        ],
        ..Pandoc::default()
    };
    let mut options = WriterOptions::default();
    options.table_of_contents = true;
    options.slide_level = Some(2);
    let mut context = Context::pure();
    let bytes = write(&doc, &options, &mut context).unwrap();
    let mut package = Archive::open(&bytes, ArchiveLimits::from_limits(&context.limits)).unwrap();
    let toc = String::from_utf8(package.read("ppt/slides/slide1.xml").unwrap().unwrap()).unwrap();
    assert!(toc.contains(r#"<a:pPr lvl="0" />"#));
    assert!(toc.contains("Minimum level"));
    assert!(!toc.contains(">Notes<"));
    let notes = String::from_utf8(
        package
            .read("ppt/notesSlides/notesSlide1.xml")
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert!(notes.contains("Column notes"));
}

fn write_with_reference(doc: &Pandoc) -> Vec<u8> {
    let reference = write(
        &Pandoc::default(),
        &WriterOptions::default(),
        &mut Context::pure(),
    )
    .unwrap();
    let limits = ArchiveLimits::from_limits(&Limits::default());
    let mut input = Archive::open(&reference, limits).unwrap();
    let mut template = ArchiveWriter::new();
    for path in input
        .entry_names()
        .into_iter()
        .rev()
        .map(str::to_owned)
        .collect::<Vec<_>>()
    {
        let xml = String::from_utf8(input.read(&path).unwrap().unwrap()).unwrap();
        let xml = match path.as_str() {
            "ppt/slideLayouts/slideLayout2.xml" => xml.replace(
                r#"id="3" name="obj""#,
                r#"id="27" name="Body &amp; Content""#,
            ),
            "ppt/slideMasters/slideMaster1.xml"
            | "ppt/slideMasters/_rels/slideMaster1.xml.rels" => {
                xml.split_once("?>").unwrap().1.replace(" />", "/>")
            }
            _ => xml,
        };
        template.write_deflated(&path, xml.as_bytes()).unwrap();
    }
    let host = PureHost {
        files: [("reference.pptx".into(), template.finish().unwrap())].into(),
        ..PureHost::default()
    };
    let mut options = WriterOptions::default();
    options.reference_doc = Some("reference.pptx".into());
    write(doc, &options, &mut Context::new(Box::new(host))).unwrap()
}

#[test]
fn pptx_reference_orders_manifest_and_presentation_relationships() {
    let doc = Pandoc {
        blocks: vec![
            header(1, "First"),
            para("Text"),
            header(1, "Second"),
            para("Text"),
        ],
        ..Pandoc::default()
    };
    let bytes = write_with_reference(&doc);
    let limits = ArchiveLimits::from_limits(&Limits::default());
    let mut archive = Archive::open(&bytes, limits).unwrap();
    let rels = parse_relationships(&part(&mut archive, "ppt/_rels/presentation.xml.rels"));
    let pairs: Vec<_> = rels
        .iter()
        .map(|rel| (rel.id.as_str(), rel.target.as_str()))
        .collect();
    assert_eq!(
        pairs,
        [
            ("rId2", "slides/slide1.xml"),
            ("rId3", "slides/slide2.xml"),
            ("rId1", "slideMasters/slideMaster1.xml"),
            ("rId4", "presProps.xml"),
            ("rId5", "viewProps.xml"),
            ("rId6", "tableStyles.xml"),
        ]
    );
    let manifest = part(&mut archive, "[Content_Types].xml");
    let paths: Vec<_> = manifest
        .root
        .elements()
        .filter_map(|el| el.attr_unqualified("PartName"))
        .collect();
    assert_eq!(paths[0], "/docProps/app.xml");
    assert_eq!(paths[1], "/ppt/slideLayouts/slideLayout7.xml");
    assert_eq!(paths[7], "/ppt/slideLayouts/slideLayout1.xml");
    assert_eq!(
        &paths[paths.len() - 6..],
        [
            "/docProps/core.xml",
            "/docProps/custom.xml",
            "/ppt/presentation.xml",
            "/ppt/viewProps.xml",
            "/ppt/slides/slide1.xml",
            "/ppt/slides/slide2.xml",
        ]
    );
}

#[test]
fn pptx_reference_serializes_the_master_and_presentation_xml() {
    let doc = Pandoc {
        blocks: vec![para("Body")],
        ..Pandoc::default()
    };
    let bytes = write_with_reference(&doc);
    let limits = ArchiveLimits::from_limits(&Limits::default());
    let mut archive = Archive::open(&bytes, limits).unwrap();
    for path in [
        "ppt/presentation.xml",
        "ppt/slideMasters/slideMaster1.xml",
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        "ppt/viewProps.xml",
    ] {
        let xml = String::from_utf8(archive.read(path).unwrap().unwrap()).unwrap();
        assert!(xml.starts_with(r#"<?xml version="1.0" encoding="UTF-8"?>"#));
        assert!(!xml.replace(" />", "").contains("/>"));
    }
    let main = part(&mut archive, "ppt/presentation.xml");
    let slides = main.root.child(P, "sldIdLst").unwrap();
    assert!(slides.ns_decls.is_empty());
    assert_eq!(
        slides.child(P, "sldId").unwrap().attr(R, "id"),
        Some("rId2")
    );
}

#[test]
fn pptx_reference_uses_layout_placeholders_and_formats_body_headings() {
    let doc = Pandoc {
        blocks: vec![
            header(1, "Title"),
            para("Body"),
            header(2, "Heading"),
            para("More"),
        ],
        ..Pandoc::default()
    };
    let bytes = write_with_reference(&doc);
    let limits = ArchiveLimits::from_limits(&Limits::default());
    let mut archive = Archive::open(&bytes, limits).unwrap();
    let slide = String::from_utf8(archive.read("ppt/slides/slide1.xml").unwrap().unwrap()).unwrap();
    assert!(slide.contains(&format!(
        r#"<p:sld xmlns:a="{A}" xmlns:r="{R}" xmlns:p="{P}">"#
    )));
    assert!(slide.contains(r#"<p:ph type="title" idx="0" />"#));
    assert!(slide.contains(r#"<p:cNvPr id="27" name="Body &amp; Content" />"#));
    assert!(slide.contains(r#"<p:ph type="obj" idx="1" /></p:nvPr></p:nvSpPr><p:spPr />"#));
    assert!(slide.contains(r#"<a:spcBef><a:spcPts val="3000" /></a:spcBef>"#));
    assert!(slide.contains(r#"<a:rPr b="1" /><a:t>Heading</a:t>"#));
    assert!(!slide.contains(" sz="));
    assert!(!slide.contains("clrMapOvr"));
}

fn clock_context(mode: weavon_core::CompatMode, seconds: i64, epoch: Option<&str>) -> Context {
    let mut environment = BTreeMap::new();
    if let Some(epoch) = epoch {
        environment.insert("SOURCE_DATE_EPOCH".into(), epoch.into());
    }
    let host = PureHost {
        time: weavon_core::Timestamp {
            unix_seconds: seconds,
            ..weavon_core::Timestamp::default()
        },
        environment,
        ..PureHost::default()
    };
    Context::new(Box::new(host)).with_compat(mode)
}

fn core_xml(pptx: &[u8]) -> String {
    let mut zip = Archive::open(pptx, ArchiveLimits::default()).unwrap();
    String::from_utf8(zip.read("docProps/core.xml").unwrap().unwrap()).unwrap()
}

#[test]
fn pptx_source_date_epoch_gives_byte_identical_archives() {
    use weavon_core::CompatMode;

    let doc = Pandoc {
        blocks: vec![header(1, "Same"), para("bytes")],
        ..Pandoc::default()
    };
    let options = WriterOptions::default();
    let mut first = clock_context(CompatMode::Native, 1_000, None);
    first.set_source_date_epoch(Some(1_700_000_000));
    let mut second = clock_context(CompatMode::Native, 2_000_000, None);
    second.set_source_date_epoch(Some(1_700_000_000));
    let pptx = write(&doc, &options, &mut first).unwrap();
    assert_eq!(write(&doc, &options, &mut second).unwrap(), pptx);
    let core = core_xml(&pptx);
    assert!(core.contains(
        r#"<dcterms:created xsi:type="dcterms:W3CDTF">2023-11-14T22:13:20Z</dcterms:created>"#
    ));
    assert!(core.contains(
        r#"<dcterms:modified xsi:type="dcterms:W3CDTF">2023-11-14T22:13:20Z</dcterms:modified>"#
    ));

    // In native mode the host variable gives the same fixed time.
    for seconds in [5, 86_400 * 900] {
        let mut context = clock_context(CompatMode::Native, seconds, Some("1700000000"));
        assert_eq!(write(&doc, &options, &mut context).unwrap(), pptx);
    }

    // The fixed time of the context comes before the host variable.
    let mut pinned = clock_context(CompatMode::Native, 5, Some("1700000000"));
    pinned.set_source_date_epoch(Some(0));
    let pinned = write(&doc, &options, &mut pinned).unwrap();
    assert!(core_xml(&pinned).contains("1970-01-01T00:00:00Z"));

    // With no fixed time, the host clock gives the time.
    let unpinned = |seconds| {
        let mut context = clock_context(CompatMode::Native, seconds, None);
        write(&doc, &options, &mut context).unwrap()
    };
    assert_ne!(unpinned(0), unpinned(86_400 * 400));
}

#[test]
fn pptx_compat_mode_reads_source_date_epoch_as_before() {
    use weavon_core::CompatMode;

    let doc = Pandoc {
        blocks: vec![para("x")],
        ..Pandoc::default()
    };
    let options = WriterOptions::default();
    let mut first = clock_context(CompatMode::Pandoc3_13, 1, Some("86400"));
    let mut second = clock_context(CompatMode::Pandoc3_13, 2, Some("86400"));
    let pptx = write(&doc, &options, &mut first).unwrap();
    assert_eq!(write(&doc, &options, &mut second).unwrap(), pptx);
    assert!(core_xml(&pptx).contains("1970-01-02T00:00:00Z"));
}

fn native() -> Context {
    Context::pure().with_compat(weavon_core::CompatMode::Native)
}

/// Returns the contents of the cells in the first row of the first table.
fn first_row(doc: &Pandoc) -> Vec<Vec<Block>> {
    let Some(Block::Table(table)) = doc.blocks.get(1) else {
        panic!("table")
    };
    table.head.rows[0]
        .cells
        .iter()
        .map(|cell| cell.content.clone())
        .collect()
}

fn plain(words: &[&str]) -> Vec<Block> {
    let mut inlines = Vec::new();
    for (index, word) in words.iter().enumerate() {
        if index > 0 {
            inlines.push(Inline::Space);
        }
        inlines.push(Inline::Str((*word).into()));
    }
    vec![Block::Plain(inlines)]
}

#[test]
fn xlsx_native_resolves_absolute_targets() {
    let bytes = xlsx(r#"<c r="A1"><v>1</v></c>"#, "", "/xl/worksheets/sheet.xml");
    let doc = read("xlsx", &bytes, &mut native()).unwrap();
    assert_eq!(first_row(&doc), [plain(&["1.0"])]);
    // An absolute target outside the package root is still an error.
    let bytes = xlsx("", "", "/../sheet.xml");
    assert!(read("xlsx", &bytes, &mut native()).is_err());
}

#[test]
fn xlsx_native_reads_inline_strings_and_rich_text_runs() {
    let cells = concat!(
        r#"<c r="A1" t="inlineStr"><is><t>Hello world</t></is></c>"#,
        r#"<c r="B1" t="inlineStr"><is><r><t>Hel</t></r><r><rPr><b /></rPr><t>lo</t></r></is></c>"#,
        r#"<c r="C1" t="s"><v>0</v></c>"#,
    );
    let strings =
        r#"<si><r><t xml:space="preserve">Big </t></r><r><t>Data</t></r><rPh><t>x</t></rPh></si>"#;
    let bytes = xlsx(cells, strings, "worksheets/sheet.xml");
    let doc = read("xlsx", &bytes, &mut native()).unwrap();
    assert_eq!(
        first_row(&doc),
        [
            plain(&["Hello", "world"]),
            plain(&["Hello"]),
            plain(&["Big", "Data"]),
        ]
    );
    // Compat mode keeps the output of Pandoc: no inline strings, and the
    // runs (with the phonetic run) joined with a space.
    let doc = read("xlsx", &bytes, &mut Context::pure()).unwrap();
    assert_eq!(
        first_row(&doc),
        [plain(&[]), plain(&[]), plain(&["Big", "Data", "x"])]
    );
}

#[test]
fn xlsx_native_charges_inline_strings_to_the_text_budget() {
    let mut cells = String::new();
    for row in 1..=32 {
        write!(
            cells,
            r#"<c r="A{row}" t="inlineStr"><is><t>{}</t></is></c>"#,
            "x".repeat(1024)
        )
        .unwrap();
    }
    let bytes = xlsx(&cells, "", "worksheets/sheet.xml");
    let mut context = native();
    context.limits.max_input_size = 8 * 1024;
    assert!(
        read("xlsx", &bytes, &mut context)
            .unwrap_err()
            .to_string()
            .contains("Cell text exceeds")
    );
}

fn grouped_pptx(tree: &str) -> Vec<u8> {
    zipped(&[
        (
            "ppt/presentation.xml",
            &format!(
                r#"<p:presentation xmlns:p="{P}" xmlns:r="{R}"><p:sldIdLst><p:sldId r:id="slide" /></p:sldIdLst></p:presentation>"#
            ),
        ),
        (
            "ppt/_rels/presentation.xml.rels",
            &format!(
                r#"<Relationships xmlns="{RELS}"><Relationship Id="slide" Type="{R}/slide" Target="slides/slide1.xml" /></Relationships>"#
            ),
        ),
        (
            "ppt/slides/slide1.xml",
            &format!(
                r#"<p:sld xmlns:p="{P}" xmlns:a="{A}"><p:cSld><p:spTree>{tree}</p:spTree></p:cSld></p:sld>"#
            ),
        ),
    ])
}

fn text_shape(text: &str) -> String {
    format!(r#"<p:sp><p:txBody><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"#)
}

#[test]
fn pptx_native_reads_nested_group_shapes() {
    let group_props = r#"<p:nvGrpSpPr><p:cNvPr id="9" name="G" /></p:nvGrpSpPr><p:grpSpPr />"#;
    let tree = format!(
        "{}<p:grpSp>{group_props}{}<p:grpSp>{group_props}{}</p:grpSp></p:grpSp>{}",
        text_shape("before"),
        text_shape("outer"),
        text_shape("inner"),
        text_shape("after"),
    );
    let bytes = grouped_pptx(&tree);
    let doc = read("pptx", &bytes, &mut native()).unwrap();
    assert_eq!(
        doc.blocks,
        [
            untitled_slide_heading(),
            para("before"),
            para("outer"),
            para("inner"),
            para("after"),
        ]
    );
    // Compat mode ignores group shapes, as Pandoc does.
    let doc = read("pptx", &bytes, &mut Context::pure()).unwrap();
    assert_eq!(
        doc.blocks,
        [untitled_slide_heading(), para("before"), para("after")]
    );
}

#[test]
fn pptx_native_reads_deep_group_shapes_on_two_mib_stack() {
    on_small_stack(|| {
        let mut context = native();
        context.limits.max_nesting_depth = 2100;
        let tree = format!(
            "{}{}{}",
            "<p:grpSp>".repeat(2000),
            text_shape("deep"),
            "</p:grpSp>".repeat(2000)
        );
        let doc = read("pptx", &grouped_pptx(&tree), &mut context).unwrap();
        assert_eq!(doc.blocks, [untitled_slide_heading(), para("deep")]);
    });
}

#[test]
fn pptx_reference_keeps_the_notes_master_only_for_speaker_notes() {
    let with_notes = Pandoc {
        blocks: vec![
            header(1, "Chapter"),
            para("Body"),
            Block::div(
                Attr::new("", vec!["notes".into()], vec![]),
                vec![para("Speaker notes")],
            ),
        ],
        ..Pandoc::default()
    };
    let reference = write(&with_notes, &WriterOptions::default(), &mut Context::pure()).unwrap();
    let mut context = Context::new(Box::new(PureHost {
        files: [("reference.pptx".into(), reference)].into(),
        ..PureHost::default()
    }));
    let mut options = WriterOptions::default();
    options.reference_doc = Some("reference.pptx".into());
    let mut no_notes = Pandoc {
        blocks: vec![para("Body")],
        ..Pandoc::default()
    };
    no_notes
        .meta
        .insert("date", MetaValue::MetaString("2023-11-14".into()));
    for (doc, keep_notes) in [(&no_notes, false), (&with_notes, true)] {
        let bytes = write(doc, &options, &mut context).unwrap();
        let mut archive = Archive::open(&bytes, ArchiveLimits::default()).unwrap();
        assert_eq!(
            archive.contains("ppt/notesMasters/notesMaster1.xml"),
            keep_notes
        );
        assert_eq!(
            archive.contains("ppt/notesMasters/_rels/notesMaster1.xml.rels"),
            keep_notes
        );
        let main = part(&mut archive, "ppt/presentation.xml");
        assert_eq!(main.root.child(P, "notesMasterIdLst").is_some(), keep_notes);
        let rels = parse_relationships(&part(&mut archive, "ppt/_rels/presentation.xml.rels"));
        assert_eq!(
            rels.iter().any(|rel| rel.kind.ends_with("/notesMaster")),
            keep_notes
        );
        if !keep_notes {
            let slide =
                String::from_utf8(archive.read("ppt/slides/slide1.xml").unwrap().unwrap()).unwrap();
            assert!(slide.contains(r#"<a:pPr lvl="0" indent="0" marL="0"><a:buNone /></a:pPr>"#));
            assert!(slide.contains("<a:t>2023-11-14</a:t>"));
        }
    }
}
