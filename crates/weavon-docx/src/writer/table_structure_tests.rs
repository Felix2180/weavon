#![allow(clippy::unwrap_used)]

use weavon_ast::{
    Alignment, Attr, Block, Caption, Cell, ColSpec, ColWidth, Inline, Pandoc, Row, Table, TableBody,
};
use weavon_core::{BinaryWriter, CompatMode, Context, WriterOptions};

fn document(blocks: Vec<Block>, mode: CompatMode) -> String {
    let mut context = Context::pure();
    context.set_compat_mode(mode);
    let doc = Pandoc {
        blocks,
        ..Pandoc::default()
    };
    let bytes = super::DocxWriter
        .write(&doc, &WriterOptions::default(), &mut context)
        .unwrap();
    let mut archive =
        weavon_archive::zip::Archive::open(&bytes, weavon_archive::zip::ArchiveLimits::default())
            .unwrap();
    String::from_utf8(archive.read("word/document.xml").unwrap().unwrap()).unwrap()
}

/// Word reports unreadable content for a table with no row and for a cell
/// whose last element is not a paragraph.
fn assert_word_reads_the_tables(label: &str, xml: &str) {
    for (start, _) in xml.match_indices("<w:tbl>") {
        let rest = &xml[start..];
        let row = rest.find("<w:tr>");
        let end = rest.find("</w:tbl>");
        assert!(
            matches!((row, end), (Some(row), Some(end)) if row < end),
            "{label}: table with no row in {xml}"
        );
    }
    assert!(
        !xml.contains("</w:tbl></w:tc>"),
        "{label}: cell ends with a table in {xml}"
    );
}

fn text(value: &str) -> Block {
    Block::Plain(vec![Inline::Str(value.into())])
}

fn caption(value: &str) -> Caption {
    Caption {
        short: None,
        long: vec![text(value)],
    }
}

fn empty_figure() -> Block {
    Block::figure(Attr::default(), caption("Cap"), Vec::new())
}

fn table(columns: usize, rows: Vec<Vec<Block>>, title: &str) -> Block {
    Block::Table(Box::new(Table {
        caption: caption(title),
        col_specs: vec![
            ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidthDefault,
            };
            columns
        ],
        bodies: vec![TableBody {
            body: rows
                .into_iter()
                .map(|cells| Row {
                    cells: cells
                        .into_iter()
                        .map(|block| Cell {
                            content: vec![block],
                            ..Cell::default()
                        })
                        .collect(),
                    ..Row::default()
                })
                .collect(),
            ..TableBody::default()
        }],
        ..Table::default()
    }))
}

fn inputs() -> Vec<(&'static str, Vec<Block>)> {
    vec![
        ("figure with no content", vec![empty_figure()]),
        (
            "figure with an identifier and no content",
            vec![Block::figure(
                Attr::new("fig", Vec::new(), Vec::new()),
                caption("Cap"),
                Vec::new(),
            )],
        ),
        (
            "figure with no content in a list",
            vec![Block::BulletList(vec![vec![empty_figure()]])],
        ),
        (
            "figure with no content in a quote",
            vec![Block::BlockQuote(vec![empty_figure()])],
        ),
        (
            "figure with no content in a figure",
            vec![Block::figure(
                Attr::default(),
                caption("Outer"),
                vec![empty_figure()],
            )],
        ),
        ("table with no row", vec![table(1, Vec::new(), "Cap")]),
        ("table with no column", vec![table(0, vec![vec![]], "Cap")]),
        (
            "table with no row in a figure",
            vec![Block::figure(
                Attr::default(),
                caption("Outer"),
                vec![table(1, Vec::new(), "")],
            )],
        ),
        (
            "table with no row in a cell",
            vec![table(1, vec![vec![table(1, Vec::new(), "")]], "")],
        ),
        (
            "table in a cell",
            vec![table(
                1,
                vec![vec![table(1, vec![vec![text("x")]], "")]],
                "",
            )],
        ),
        (
            "text and a table in a cell",
            vec![table(
                1,
                vec![vec![Block::div(
                    Attr::default(),
                    vec![text("a"), table(1, vec![vec![text("x")]], "")],
                )]],
                "",
            )],
        ),
        (
            "table in a figure",
            vec![Block::figure(
                Attr::default(),
                caption("Outer"),
                vec![table(1, vec![vec![text("x")]], "")],
            )],
        ),
    ]
}

#[test]
fn every_table_has_a_row_and_every_cell_ends_with_a_paragraph() {
    for mode in [CompatMode::Pandoc3_14, CompatMode::Native] {
        for (label, blocks) in inputs() {
            assert_word_reads_the_tables(label, &document(blocks, mode));
        }
    }
}

#[test]
fn a_table_or_figure_with_no_content_keeps_its_caption() {
    for mode in [CompatMode::Pandoc3_14, CompatMode::Native] {
        for blocks in [
            vec![empty_figure()],
            vec![table(1, Vec::new(), "Cap")],
            vec![table(0, vec![vec![]], "Cap")],
        ] {
            let xml = document(blocks, mode);
            assert!(xml.contains(">Cap</w:t>"), "{xml}");
        }
    }
}

#[test]
fn a_cell_that_ends_with_a_table_gets_an_empty_paragraph_after_it() {
    let inner = table(1, vec![vec![text("x")]], "");
    let xml = document(
        vec![table(1, vec![vec![inner]], "")],
        CompatMode::Pandoc3_14,
    );
    assert!(xml.contains("</w:tbl><w:p /></w:tc>"), "{xml}");
}
