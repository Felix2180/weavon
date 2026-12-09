#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use weavon_ast::{
    Alignment, Attr, Block, Caption, Cell, ColSpec, ColWidth, Inline, Meta, MetaValue, Pandoc, Row,
    Table, TableBody,
};
use weavon_core::{BinaryWriter, CompatMode, Context, WriterOptions};

struct Parts {
    document: String,
    footnotes: String,
    styles: String,
}

fn write(blocks: Vec<Block>, mode: CompatMode) -> Parts {
    let mut context = Context::pure();
    context.set_compat_mode(mode);
    let mut meta = Meta::default();
    meta.0.insert(
        "title".into(),
        MetaValue::MetaInlines(vec![Inline::Str("T".into())]),
    );
    let doc = Pandoc {
        meta,
        blocks,
        ..Pandoc::default()
    };
    let bytes = super::DocxWriter
        .write(&doc, &WriterOptions::default(), &mut context)
        .unwrap();
    let mut archive =
        weavon_archive::zip::Archive::open(&bytes, weavon_archive::zip::ArchiveLimits::default())
            .unwrap();
    let mut part = |name| String::from_utf8(archive.read(name).unwrap().unwrap()).unwrap();
    Parts {
        document: part("word/document.xml"),
        footnotes: part("word/footnotes.xml"),
        styles: part("word/styles.xml"),
    }
}

fn para(text: &str) -> Block {
    Block::Para(vec![Inline::Str(text.into())])
}

fn sample() -> Vec<Block> {
    let entry = Block::div(
        Attr::new("ref-a", vec!["csl-entry".into()], Vec::new()),
        vec![para("Smith, J. 2020.")],
    );
    vec![
        Block::header(1, Attr::default(), vec![Inline::Str("H1".into())]),
        Block::header(2, Attr::default(), vec![Inline::Str("H2".into())]),
        Block::header(3, Attr::default(), vec![Inline::Str("H3".into())]),
        Block::Para(vec![
            Inline::Str("Body".into()),
            Inline::Note(vec![para("Note."), Block::BlockQuote(vec![para("Quote.")])]),
        ]),
        Block::Table(Box::new(Table {
            caption: Caption {
                short: None,
                long: vec![Block::Plain(vec![Inline::Str("Cap".into())])],
            },
            col_specs: vec![ColSpec {
                align: Alignment::AlignDefault,
                width: ColWidth::ColWidthDefault,
            }],
            bodies: vec![TableBody {
                body: vec![Row {
                    cells: vec![Cell {
                        content: vec![Block::Plain(vec![Inline::Str("1".into())])],
                        ..Cell::default()
                    }],
                    ..Row::default()
                }],
                ..TableBody::default()
            }],
            ..Table::default()
        })),
        Block::div(
            Attr::new("refs", vec!["references".into()], Vec::new()),
            vec![entry],
        ),
    ]
}

fn values(xml: &str, prefix: &str) -> BTreeSet<String> {
    xml.split(prefix)
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .map(str::to_owned)
        .collect()
}

/// Returns the `w:style` element with the identifier `id`.
fn style<'a>(styles: &'a str, id: &str) -> &'a str {
    let start = styles
        .find(&format!(r#"w:styleId="{id}""#))
        .unwrap_or_else(|| panic!("no style {id}"));
    let rest = &styles[start..];
    &rest[..rest.find("</w:style>").unwrap()]
}

#[test]
fn each_style_that_the_package_names_is_defined() {
    for mode in [CompatMode::Pandoc3_14, CompatMode::Native] {
        let parts = write(sample(), mode);
        let defined = values(&parts.styles, r#"w:styleId=""#);
        let mut used = BTreeSet::new();
        for part in [&parts.document, &parts.footnotes] {
            for element in ["pStyle", "rStyle", "tblStyle"] {
                used.extend(values(part, &format!(r#"<w:{element} w:val=""#)));
            }
        }
        for element in ["basedOn", "link", "next"] {
            used.extend(values(&parts.styles, &format!(r#"<w:{element} w:val=""#)));
        }
        let missing: Vec<_> = used.difference(&defined).collect();
        assert!(missing.is_empty(), "{mode:?}: {missing:?}");
    }
}

#[test]
fn compat_headings_and_title_use_the_sizes_of_pandoc() {
    let styles = write(sample(), CompatMode::Pandoc3_14).styles;
    for (id, half_points) in [
        ("Title", 56),
        ("Heading1", 40),
        ("Heading2", 32),
        ("Heading3", 28),
    ] {
        let element = style(&styles, id);
        assert!(
            element.contains(&format!(r#"<w:sz w:val="{half_points}" />"#)),
            "{element}"
        );
        assert!(!element.contains("<w:b />"), "{element}");
    }
}

#[test]
fn compat_defines_the_style_ids_of_the_pandoc_default() {
    let styles = write(Vec::new(), CompatMode::Pandoc3_14).styles;
    let mut ids = vec![
        "Bibliography".to_owned(),
        "Caption".into(),
        "FootnoteBlockText".into(),
        "DefaultParagraphFont".into(),
        "TitleChar".into(),
        "SubtitleChar".into(),
    ];
    ids.extend((1..=9).map(|level| format!("Heading{level}Char")));
    for id in ids {
        style(&styles, &id);
    }
}

#[test]
fn a_block_quote_in_a_note_uses_the_footnote_block_style_in_compat_mode() {
    let note = vec![Block::Para(vec![Inline::Note(vec![
        para("Note."),
        Block::BlockQuote(vec![para("Quote.")]),
    ])])];
    let compat = write(note.clone(), CompatMode::Pandoc3_14).footnotes;
    assert!(
        compat.contains(r#"<w:pStyle w:val="FootnoteBlockText" />"#),
        "{compat}"
    );
    assert!(
        !compat.contains(r#"<w:pStyle w:val="BlockText" />"#),
        "{compat}"
    );
    let native = write(note, CompatMode::Native).footnotes;
    assert!(
        native.contains(r#"<w:pStyle w:val="BlockText" />"#),
        "{native}"
    );
}
