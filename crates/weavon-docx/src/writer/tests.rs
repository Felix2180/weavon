#![allow(clippy::unwrap_used)]

use weavon_ast::Pandoc;
use weavon_core::{BinaryWriter, Context, WriterOptions};

#[test]
fn writer_limits_work_on_a_two_mib_stack() {
    use weavon_ast::{Alignment, Block, Cell, ColSpec, ColWidth, Inline, Row, Table};
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let mut context = Context::pure();
            let options = WriterOptions::default();
            let writer = super::DocxWriter;
            let mut inline = Inline::Str("text".into());
            for _ in 0..110 {
                inline = Inline::Emph(vec![inline]);
            }
            let mut doc = Pandoc {
                blocks: vec![Block::Para(vec![inline])],
                ..Pandoc::default()
            };
            assert!(writer.write(&doc, &options, &mut context).is_ok());
            let mut block = doc.blocks.pop().unwrap();
            for _ in 0..50 {
                block = Block::BlockQuote(vec![block]);
            }
            doc.blocks.push(block);
            assert!(writer.write(&doc, &options, &mut context).is_err());
            let mut blocks = vec![Block::Para(vec![Inline::Str("Nested note".into())])];
            for _ in 0..50 {
                blocks = vec![Block::Para(vec![Inline::Note(blocks)])];
            }
            doc.blocks = blocks;
            assert!(writer.write(&doc, &options, &mut context).is_ok());

            let mut meta = weavon_ast::MetaValue::MetaBool(false);
            for _ in 0..400 {
                meta = weavon_ast::MetaValue::MetaList(vec![meta]);
            }
            doc.meta.0.insert("nested".into(), meta);
            assert!(writer.write(&doc, &options, &mut context).is_err());
            doc.meta.0.clear();

            let mut table = Table {
                col_specs: vec![
                    ColSpec {
                        align: Alignment::AlignDefault,
                        width: ColWidth::ColWidthDefault
                    };
                    500
                ],
                head: weavon_ast::TableHead {
                    rows: vec![Row::default(); 100],
                    ..Default::default()
                },
                ..Default::default()
            };
            doc.blocks = vec![Block::Table(Box::new(table.clone()))];
            context.limits.max_table_cells = 20_000;
            assert!(writer.write(&doc, &options, &mut context).is_err());
            table.col_specs.truncate(1);
            table.head.rows.truncate(1);
            table.head.rows[0].cells.push(Cell {
                col_span: i64::MAX,
                ..Cell::default()
            });
            doc.blocks = vec![Block::Table(Box::new(table))];
            assert!(writer.write(&doc, &options, &mut context).is_ok());
            context.limits.max_archive_size = 100;
            assert!(
                writer
                    .write(&Pandoc::default(), &options, &mut context)
                    .is_err()
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn writes_sixteen_default_members_in_order() {
    use weavon_archive::xml::{XmlLimits, XmlOptions, parse};
    use weavon_archive::zip::{Archive, ArchiveLimits};

    let output = super::DocxWriter
        .write(
            &Pandoc::default(),
            &WriterOptions::default(),
            &mut Context::pure(),
        )
        .unwrap();
    let mut archive = Archive::open(&output, ArchiveLimits::default()).unwrap();
    let expected = [
        "[Content_Types].xml",
        "_rels/.rels",
        "word/document.xml",
        "word/_rels/document.xml.rels",
        "word/_rels/footnotes.xml.rels",
        "word/numbering.xml",
        "word/styles.xml",
        "word/footnotes.xml",
        "word/comments.xml",
        "docProps/core.xml",
        "docProps/custom.xml",
        "word/settings.xml",
        "docProps/app.xml",
        "word/theme/theme1.xml",
        "word/fontTable.xml",
        "word/webSettings.xml",
    ];
    assert_eq!(archive.entry_names(), expected);
    for name in expected {
        let bytes = archive.read(name).unwrap().unwrap();
        let xml = std::str::from_utf8(&bytes).unwrap();
        if name == "word/settings.xml" {
            assert!(!xml.contains("updateFields"));
        }
        assert!(
            parse(xml, &XmlLimits::default(), XmlOptions::default()).is_ok(),
            "{name}"
        );
    }
}

#[test]
fn uses_custom_template_and_context_terms() {
    use weavon_archive::zip::{Archive, ArchiveLimits};
    use weavon_ast::{Block, Inline, MetaValue};
    use weavon_templates::Template;

    let mut doc = Pandoc {
        blocks: vec![Block::Para(vec![Inline::Str("Body & text".into())])],
        ..Pandoc::default()
    };
    doc.meta
        .0
        .insert("title".into(), MetaValue::MetaString("My title".into()));
    doc.meta.0.insert(
        "abstract".into(),
        MetaValue::MetaString("Summary text".into()),
    );
    let mut ctx = Context::pure();
    ctx.state.translations = Some(
        [
            ("Abstract".into(), "Summary & scope".into()),
            ("Contents".into(), "Index".into()),
            ("ListOfFigures".into(), "Figure index".into()),
            ("ListOfTables".into(), "Table index".into()),
        ]
        .into_iter()
        .collect(),
    );
    let mut options = WriterOptions::default();
    options.table_of_contents = true;
    options.list_of_figures = true;
    options.list_of_tables = true;
    options.template = Some(Template::compile(
        "test",
        concat!(
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#,
            r#"<w:p>$title$<w:r><w:t>$abstract-title$</w:t></w:r></w:p>"#,
            "$toc$$lof$$lot$$abstract$$body$$sectpr$</w:body></w:document>"
        ),
        8,
        &mut |_| Err::<String, &str>("Unexpected partial"),
    ).unwrap());
    let output = super::DocxWriter.write(&doc, &options, &mut ctx).unwrap();
    let mut archive = Archive::open(&output, ArchiveLimits::default()).unwrap();
    let xml = String::from_utf8(archive.read("word/document.xml").unwrap().unwrap()).unwrap();
    for value in [
        "My title",
        "Summary &amp; scope",
        r#"<w:docPartGallery w:val="Table of Contents" />"#,
        ">Table of Contents</w:t>",
        r#"<w:docPartGallery w:val="List of Figures" />"#,
        ">Figure index</w:t>",
        r#"<w:docPartGallery w:val="List of Tables" />"#,
        ">Table index</w:t>",
        "Summary text",
        "Body &amp; text",
    ] {
        assert!(xml.contains(value), "{value}");
    }
    doc.meta.0.insert(
        "toc-title".into(),
        MetaValue::MetaString("Outline & index".into()),
    );
    let output = super::DocxWriter.write(&doc, &options, &mut ctx).unwrap();
    let xml = document_xml(&output, "word/document.xml");
    assert!(xml.contains(r#"<w:docPartGallery w:val="Table of Contents" />"#));
    assert!(xml.contains(">Outline &amp; index</w:t>"));
}

#[test]
fn list_titles_use_lazy_translations() {
    use weavon_ast::MetaValue;

    let mut doc = Pandoc::default();
    // Keep the translation loader pending until the writer renders the list titles.
    doc.meta.0.insert(
        "abstract-title".into(),
        MetaValue::MetaString("Summary".into()),
    );
    let mut context = Context::pure();
    context.set_lazy_translations(Box::new(|context| {
        context.set_translations(Some(
            [
                ("ListOfFigures".into(), "Figure index".into()),
                ("ListOfTables".into(), "Table index".into()),
            ]
            .into(),
        ));
    }));
    let mut options = WriterOptions::default();
    options.list_of_figures = true;
    options.list_of_tables = true;

    let output = super::DocxWriter
        .write(&doc, &options, &mut context)
        .unwrap();
    let xml = document_xml(&output, "word/document.xml");
    assert!(xml.contains(">Figure index</w:t>"));
    assert!(xml.contains(">Table index</w:t>"));
}

fn document_xml(bytes: &[u8], part: &str) -> String {
    use weavon_archive::zip::{Archive, ArchiveLimits};

    let mut archive = Archive::open(bytes, ArchiveLimits::default()).unwrap();
    String::from_utf8(archive.read(part).unwrap().unwrap()).unwrap()
}

fn on_two_mib_stack(test: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

fn write_blocks(blocks: Vec<weavon_ast::Block>) -> String {
    let doc = Pandoc {
        blocks,
        ..Pandoc::default()
    };
    let bytes = super::DocxWriter
        .write(&doc, &WriterOptions::default(), &mut Context::pure())
        .unwrap();
    document_xml(&bytes, "word/document.xml")
}

#[test]
fn bibliography_paragraphs_have_spacing_and_hanging_indent() {
    use weavon_ast::{Attr, Block, Inline};

    let bibliography = Attr::new(
        "refs",
        vec!["hanging-indent".into()],
        vec![
            ("entry-spacing".into(), "1".into()),
            ("line-spacing".into(), "2".into()),
        ],
    );
    let entry = Attr::new("entry", vec!["csl-entry".into()], Vec::new());
    let xml = write_blocks(vec![Block::div(
        bibliography,
        vec![Block::div(
            entry,
            vec![Block::Para(vec![Inline::Str("Entry".into())])],
        )],
    )]);
    assert!(xml.contains(concat!(
        r#"<w:pStyle w:val="Bibliography" />"#,
        r#"<w:spacing w:line="480" w:lineRule="auto" w:after="240" />"#,
        r#"<w:ind w:left="720" w:hanging="720" />"#,
    )));
    let outer = xml.find(r#"<w:bookmarkStart w:id="10" w:name="_refs" />"#);
    let inner = xml.find(r#"<w:bookmarkStart w:id="9" w:name="_entry" />"#);
    assert!(matches!((outer, inner), (Some(outer), Some(inner)) if outer < inner));
}

#[test]
fn nested_tables_fit_on_a_two_mib_stack() {
    use weavon_ast::{Alignment, Block, Cell, ColSpec, ColWidth, Inline, Row, Table, TableBody};

    on_two_mib_stack(|| {
        let levels = Context::pure().limits.max_nesting_depth - 2;
        let mut block = Block::Plain(vec![Inline::Str("Innermost cell".into())]);
        for _ in 0..levels {
            block = Block::Table(Box::new(Table {
                col_specs: vec![ColSpec {
                    align: Alignment::AlignDefault,
                    width: ColWidth::ColWidthDefault,
                }],
                bodies: vec![TableBody {
                    body: vec![Row {
                        cells: vec![Cell {
                            content: vec![block],
                            ..Cell::default()
                        }],
                        ..Row::default()
                    }],
                    ..TableBody::default()
                }],
                ..Table::default()
            }));
        }
        let xml = write_blocks(vec![block]);
        assert_eq!(xml.matches("<w:tbl>").count(), levels);
        assert!(xml.contains("Innermost cell"));
    });
}

#[test]
fn figures_in_lists_and_divs_fit_on_a_two_mib_stack() {
    use weavon_ast::{Attr, Block, Caption, Inline};

    on_two_mib_stack(|| {
        let levels = (Context::pure().limits.max_nesting_depth - 2) / 3;
        let mut block = Block::Plain(vec![Inline::Str("Innermost figure".into())]);
        for _ in 0..levels {
            block = Block::div(
                Attr::default(),
                vec![Block::BulletList(vec![vec![Block::figure(
                    Attr::default(),
                    Caption::default(),
                    vec![block],
                )]])],
            );
        }
        let xml = write_blocks(vec![block]);
        assert_eq!(xml.matches("<w:tbl>").count(), levels);
        assert!(xml.contains("Innermost figure"));
    });
}

#[test]
fn deep_display_math_fits_on_a_two_mib_stack() {
    use weavon_ast::{Block, Inline, MathType};

    on_two_mib_stack(|| {
        let groups = (Context::pure().limits.max_nesting_depth - 4) / 2;
        let formula = format!("{}x{}", "x^{".repeat(groups), "}".repeat(groups));
        let xml = write_blocks(vec![Block::Para(vec![Inline::Math(
            MathType::DisplayMath,
            formula.into(),
        )])]);
        assert!(xml.contains("<m:oMathPara>"));
        assert_eq!(xml.matches("<m:sSup>").count(), groups);
    });
}

#[test]
fn uses_the_configured_nesting_limit() {
    use weavon_ast::{Block, Inline, MetaValue};

    let mut context = Context::pure();
    context.limits.max_nesting_depth = 512;
    let mut quote = Block::Para(vec![Inline::Str("Deep quote".into())]);
    for _ in 0..200 {
        quote = Block::BlockQuote(vec![quote]);
    }
    let mut list = Block::Plain(vec![Inline::Str("Deep list".into())]);
    for _ in 0..150 {
        list = Block::BulletList(vec![vec![list]]);
    }
    let mut nested = MetaValue::MetaBool(false);
    for _ in 0..400 {
        nested = MetaValue::MetaList(vec![nested]);
    }
    let mut doc = Pandoc {
        blocks: vec![quote, list],
        ..Pandoc::default()
    };
    doc.meta.0.insert("nested".into(), nested);
    let bytes = super::DocxWriter
        .write(&doc, &WriterOptions::default(), &mut context)
        .unwrap();
    let xml = document_xml(&bytes, "word/document.xml");
    assert!(xml.contains("Deep quote"));
    assert!(xml.contains("Deep list"));
}

#[test]
fn allocates_unique_comment_ids_for_explicit_and_generated_ids() {
    use weavon_ast::{Attr, Block, Inline};

    let mut spans = Vec::new();
    for key in ["", "9", "11", "", "9"] {
        for class in ["comment-start", "comment-end"] {
            spans.push(Inline::span(
                Attr {
                    id: key.into(),
                    classes: vec![class.into()],
                    ..Attr::default()
                },
                vec![],
            ));
        }
    }
    let doc = Pandoc {
        blocks: vec![Block::Para(spans)],
        ..Pandoc::default()
    };
    let bytes = super::DocxWriter
        .write(&doc, &WriterOptions::default(), &mut Context::pure())
        .unwrap();
    let comments = document_xml(&bytes, "word/comments.xml");
    let document = document_xml(&bytes, "word/document.xml");
    for id in 9..14 {
        assert_eq!(
            comments
                .matches(&format!("<w:comment w:id=\"{id}\""))
                .count(),
            1
        );
        for tag in ["commentRangeStart", "commentRangeEnd", "commentReference"] {
            assert_eq!(
                document.matches(&format!("<w:{tag} w:id=\"{id}\"")).count(),
                1
            );
        }
    }
}

#[test]
fn writes_custom_style_ids_and_code_background() {
    use weavon_ast::{Attr, Block, Inline};

    let doc = Pandoc {
        blocks: vec![Block::div(
            Attr {
                attributes: vec![("custom-style".into(), "My Style!".into())],
                ..Attr::default()
            },
            vec![Block::Para(vec![Inline::Str("Example".into())])],
        )],
        ..Pandoc::default()
    };
    let mut options = WriterOptions::default();
    options.highlight_style = Some("zenburn".into());
    let bytes = super::DocxWriter
        .write(&doc, &options, &mut Context::pure())
        .unwrap();
    let xml = document_xml(&bytes, "word/styles.xml");
    assert!(xml.contains(r#"<w:wordWrap w:val="off" /><w:shd w:val="clear" w:fill="303030" />"#));
    assert!(xml.contains(r#"w:customStyle="1" w:styleId="MyStyle!"><w:name w:val="My Style!" /><w:basedOn w:val="BodyText" /><w:qFormat />"#));
}

#[test]
fn template_rendering_uses_the_remaining_byte_budget() {
    use weavon_ast::{Block, Inline};
    use weavon_templates::Template;

    let doc = Pandoc {
        blocks: vec![Block::Para(vec![Inline::Str("x".repeat(40_000).into())])],
        ..Pandoc::default()
    };
    let mut context = Context::pure();
    context.limits.max_archive_size = 120_000;
    let mut options = WriterOptions::default();
    let template = |source| {
        Template::compile("test", source, 8, &mut |_| {
            Err::<String, &str>("Unexpected partial")
        })
        .unwrap()
    };
    options.template = Some(template("<doc>$body$</doc>"));
    super::DocxWriter
        .write(&doc, &options, &mut context)
        .unwrap();
    options.template = Some(template("<doc>$body$$body$</doc>"));
    let error = super::DocxWriter
        .write(&doc, &options, &mut context)
        .unwrap_err();
    assert_eq!(error.to_string(), "DOCX output exceeds the byte limit.");
}

/// Returns the paragraphs that are open at byte `at` of `xml`.
fn open_paragraphs(xml: &str, at: usize) -> usize {
    let before = &xml[..at];
    before.matches("<w:p>").count() - before.matches("</w:p>").count()
}

#[test]
fn code_block_bookmark_surrounds_the_paragraph_at_body_level() {
    use weavon_ast::{Attr, Block, Inline};

    let code = |id: &str| Block::code_block(Attr::new(id, vec![], vec![]), "x = 1".into());
    let xml = write_blocks(vec![
        code("top"),
        Block::BulletList(vec![vec![
            Block::Plain(vec![Inline::Str("item".into())]),
            code("in-list"),
        ]]),
        Block::BlockQuote(vec![code("quoted")]),
    ]);
    let mut starts = 0;
    for (at, _) in xml.match_indices("<w:bookmarkStart ") {
        assert_eq!(open_paragraphs(&xml, at), 0, "{xml}");
        let paragraph = xml[at..].find("<w:p>").unwrap();
        let code = xml[at..].find("SourceCode").unwrap();
        assert!(paragraph < code, "{xml}");
        starts += 1;
    }
    let mut ends = 0;
    for (at, _) in xml.match_indices("<w:bookmarkEnd ") {
        assert_eq!(open_paragraphs(&xml, at), 0, "{xml}");
        let previous = xml[..at].rfind("</w:p>").unwrap();
        assert!(
            xml[previous..at]
                .trim_start_matches("</w:p>")
                .trim()
                .is_empty()
        );
        ends += 1;
    }
    assert_eq!(starts, 3, "{xml}");
    assert_eq!(ends, 3, "{xml}");
}

/// Writes an empty document with `reference` as the reference document and
/// returns its settings part.
fn settings_with_reference(reference: Vec<u8>) -> String {
    let host = weavon_core::PureHost {
        files: std::collections::BTreeMap::from([("ref.docx".into(), reference)]),
        ..weavon_core::PureHost::default()
    };
    let mut options = WriterOptions::default();
    options.reference_doc = Some("ref.docx".into());
    let bytes = super::DocxWriter
        .write(
            &Pandoc::default(),
            &options,
            &mut Context::new(Box::new(host)),
        )
        .unwrap();
    document_xml(&bytes, "word/settings.xml")
}

/// Returns `archive` with the entry `name` replaced by `xml`.
fn replace_entry(archive: &[u8], name: &str, xml: &str) -> Vec<u8> {
    use weavon_archive::zip::{Archive, ArchiveLimits, ArchiveWriter};

    let mut source = Archive::open(archive, ArchiveLimits::default()).unwrap();
    let mut output = ArchiveWriter::new();
    let names: Vec<String> = source
        .entry_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    for entry in names {
        let bytes = if entry == name {
            xml.as_bytes().to_vec()
        } else {
            source.read(&entry).unwrap().unwrap()
        };
        output.write_deflated(&entry, &bytes).unwrap();
    }
    output.finish().unwrap()
}

#[test]
fn settings_have_an_empty_rsids_element_when_the_reference_has_none() {
    let base = super::DocxWriter
        .write(
            &Pandoc::default(),
            &WriterOptions::default(),
            &mut Context::pure(),
        )
        .unwrap();
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let without = replace_entry(
        &base,
        "word/settings.xml",
        &format!(
            r#"<w:settings xmlns:w="{w}"><w:listSeparator w:val=";"/><w:zoom w:percent="90"/></w:settings>"#
        ),
    );
    let settings = settings_with_reference(without);
    assert!(
        settings.ends_with(
            "<w:zoom w:percent=\"90\" /><w:rsids>\n  </w:rsids><w:listSeparator w:val=\";\" /></w:settings>"
        ),
        "{settings}"
    );

    let with = replace_entry(
        &base,
        "word/settings.xml",
        &format!(
            r#"<w:settings xmlns:w="{w}"><w:rsids><w:rsidRoot w:val="00A1"/></w:rsids><w:zoom w:percent="90"/></w:settings>"#
        ),
    );
    let settings = settings_with_reference(with);
    assert!(
        settings.ends_with(
            "<w:zoom w:percent=\"90\" /><w:rsids><w:rsidRoot w:val=\"00A1\" /></w:rsids></w:settings>"
        ),
        "{settings}"
    );
}

#[test]
fn reports_each_local_image_once_as_a_loaded_resource() {
    use weavon_ast::{Attr, Block, Inline, Target};
    use weavon_core::LogMessage;

    const GIF: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff\x21\xf9\x04\x01\x00\x00\x00\x00\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x01\x44\x00\x3b";
    let image = |url: &str| {
        Inline::image(
            Attr::default(),
            vec![Inline::Str("alt".into())],
            Target {
                url: url.into(),
                title: weavon_ast::Text::default(),
            },
        )
    };
    let doc = Pandoc {
        blocks: vec![Block::Para(vec![
            image("chap1/spider.gif"),
            image("chap1/spider.gif"),
            image("moon.gif"),
            image("data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7"),
        ])],
        ..Pandoc::default()
    };
    let host = weavon_core::PureHost {
        files: std::collections::BTreeMap::from([
            ("chap1/spider.gif".into(), GIF.to_vec()),
            ("images/moon.gif".into(), GIF.to_vec()),
        ]),
        ..weavon_core::PureHost::default()
    };
    let mut context = Context::new(Box::new(host));
    context.state.resource_path = vec![".".into(), "images".into()];
    super::DocxWriter
        .write(&doc, &WriterOptions::default(), &mut context)
        .unwrap();
    let loaded: Vec<_> = context
        .log()
        .iter()
        .filter(|message| matches!(message, LogMessage::LoadedResource(..)))
        .cloned()
        .collect();
    assert_eq!(
        loaded,
        [
            LogMessage::LoadedResource("chap1/spider.gif".into(), "chap1/spider.gif".into()),
            LogMessage::LoadedResource("moon.gif".into(), "images/moon.gif".into()),
        ]
    );
}

/// Pandoc 3.13 adds the `SourceCode` paragraph style that a reference lacks
/// when highlighting is on, based on `Normal` and linked to the verbatim
/// character style.
#[test]
fn highlighting_adds_a_linked_source_code_style() {
    let base = super::DocxWriter
        .write(
            &Pandoc::default(),
            &WriterOptions::default(),
            &mut Context::pure(),
        )
        .unwrap();
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let reference = replace_entry(
        &base,
        "word/styles.xml",
        &format!(
            r#"<w:styles xmlns:w="{w}"><w:style w:type="character" w:styleId="Code"><w:name w:val="Verbatim Char"/></w:style></w:styles>"#
        ),
    );
    let style = |link: &str, shading: &str| {
        format!(
            r#"<w:style w:type="paragraph" w:customStyle="1" w:styleId="SourceCode"><w:name w:val="Source Code" /><w:basedOn w:val="Normal" /><w:link w:val="{link}" /><w:pPr><w:wordWrap w:val="off" />{shading}</w:pPr></w:style>"#
        )
    };
    let zenburn = r#"<w:shd w:val="clear" w:fill="303030" />"#;
    for (theme, reference, expected) in [
        ("pygments", Some(&reference), style("Code", "")),
        ("zenburn", Some(&reference), style("Code", zenburn)),
        ("zenburn", None, style("VerbatimChar", zenburn)),
    ] {
        let mut files = std::collections::BTreeMap::new();
        let mut options = WriterOptions::default();
        options.highlight_style = Some(theme.into());
        if let Some(reference) = reference {
            files.insert("ref.docx".into(), reference.clone());
            options.reference_doc = Some("ref.docx".into());
        }
        let host = weavon_core::PureHost {
            files,
            ..weavon_core::PureHost::default()
        };
        let bytes = super::DocxWriter
            .write(
                &Pandoc::default(),
                &options,
                &mut Context::new(Box::new(host)),
            )
            .unwrap();
        let xml = document_xml(&bytes, "word/styles.xml");
        assert!(xml.contains(&expected), "{theme}: {xml}");
    }
}

/// Pandoc 3.13 writes the section of its default reference document with
/// the indentation of the text nodes inside the footnote properties.
#[test]
fn the_default_section_keeps_the_reference_indentation() {
    let bytes = super::DocxWriter
        .write(
            &Pandoc::default(),
            &WriterOptions::default(),
            &mut Context::pure(),
        )
        .unwrap();
    let xml = document_xml(&bytes, "word/document.xml");
    let expected = "<w:footnotePr>\n        \n                \n        <w:numRestart w:val=\"eachSect\" />\n        \n              \n      </w:footnotePr>";
    assert!(xml.contains(expected), "{xml}");
}

#[test]
fn native_mode_rasterizes_svg_to_2x_png_and_compat_mode_keeps_svg() {
    use weavon_archive::media::image_size_and_mime;
    use weavon_archive::zip::{Archive, ArchiveLimits};
    use weavon_ast::{Attr, Block, Inline, Target};
    use weavon_core::{CompatMode, MediaItem};

    let svg =
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60" viewBox="0 0 120 60">
<defs><filter id="blur"/></defs>
<rect x="4" y="4" width="112" height="52" rx="6" fill="#2563eb" filter="url(#blur)"/>
</svg>"##;

    let doc = Pandoc {
        blocks: vec![Block::Para(vec![Inline::image(
            Attr::default(),
            vec![Inline::Str("diagram".into())],
            Target::new("media/diagram-1.svg", ""),
        )])],
        ..Pandoc::default()
    };

    // Native mode rasterizes SVG to 2x PNG (240x120) and warns on unsupported <filter>.
    let mut native_ctx = Context::pure();
    native_ctx.set_compat_mode(CompatMode::Native);
    native_ctx.media.insert(
        "media/diagram-1.svg",
        MediaItem {
            mime_type: "image/svg+xml".into(),
            contents: svg.to_vec(),
        },
    );
    let native_docx = super::DocxWriter
        .write(&doc, &WriterOptions::default(), &mut native_ctx)
        .unwrap();
    let mut archive = Archive::open(&native_docx, ArchiveLimits::default()).unwrap();
    let png_name = archive
        .entry_names()
        .into_iter()
        .find(|name| name.starts_with("word/media/") && name.ends_with(".png"))
        .map(str::to_owned)
        .unwrap();
    assert!(
        !archive
            .entry_names()
            .iter()
            .any(|name| name.ends_with(".svg")),
        "native DOCX should embed PNG instead of raw SVG"
    );
    let png_bytes = archive.read(&png_name).unwrap().unwrap();
    let (dims, mime) = image_size_and_mime(&png_bytes, None);
    assert_eq!(mime, Some("image/png"));
    assert_eq!(dims, Some((240, 120)));
    let types = String::from_utf8(archive.read("[Content_Types].xml").unwrap().unwrap()).unwrap();
    assert!(
        types.contains(&format!(
            "PartName=\"/{png_name}\" ContentType=\"image/png\""
        )),
        "{types}"
    );
    assert!(
        native_ctx
            .diagnostics()
            .iter()
            .any(|d| d.code == "W_SVG_FEATURE_UNSUPPORTED"),
        "expected W_SVG_FEATURE_UNSUPPORTED diagnostic, got {:?}",
        native_ctx.diagnostics()
    );

    // Compat mode keeps the original SVG untouched without rasterizing.
    let mut compat_ctx = Context::pure();
    compat_ctx.set_compat_mode(CompatMode::Pandoc3_13);
    compat_ctx.media.insert(
        "media/diagram-1.svg",
        MediaItem {
            mime_type: "image/svg+xml".into(),
            contents: svg.to_vec(),
        },
    );
    let compat_docx = super::DocxWriter
        .write(&doc, &WriterOptions::default(), &mut compat_ctx)
        .unwrap();
    let mut compat_archive = Archive::open(&compat_docx, ArchiveLimits::default()).unwrap();
    let svg_name = compat_archive
        .entry_names()
        .into_iter()
        .find(|name| name.starts_with("word/media/") && name.ends_with(".svg"))
        .map(str::to_owned)
        .unwrap();
    assert_eq!(compat_archive.read(&svg_name).unwrap().unwrap(), svg);
    assert!(compat_ctx.diagnostics().is_empty());
}
