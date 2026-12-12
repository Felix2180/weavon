//! Checks how the Muse writer writes a header inside a list item or a
//! definition.

use weavon_ast::{Attr, Block, Inline, ListAttributes, Meta, Pandoc};
use weavon_core::{Context, WriterOptions};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn write(blocks: Vec<Block>) -> TestResult<String> {
    let doc = Pandoc {
        meta: Meta::default(),
        blocks,
    };
    let writer = weavon_light::writer("muse").ok_or("Missing writer.")?;
    let output = writer.write(&doc, &WriterOptions::default(), &mut Context::pure())?;
    let mut text = String::from_utf8(output.into_bytes())?;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

fn header(level: i64, id: &str, text: &str) -> Block {
    let attr = Attr {
        id: id.into(),
        ..Attr::default()
    };
    Block::header(level, attr, vec![Inline::Str(text.into())])
}

fn plain(text: &str) -> Block {
    Block::Plain(vec![Inline::Str(text.into())])
}

#[test]
fn muse_writer_writes_a_header_in_a_list_item_as_text_like_pandoc() -> TestResult {
    let cases = [
        (
            vec![Block::BulletList(vec![vec![header(1, "", "a")]])],
            " - \n\n   a\n",
        ),
        (
            vec![Block::BulletList(vec![vec![
                plain("a"),
                header(2, "", "b"),
            ]])],
            " - a\n\n   b\n",
        ),
        (
            vec![Block::BulletList(vec![vec![header(7, "", "a")]])],
            " - \n\n   a\n",
        ),
        (
            vec![Block::ordered_list(
                ListAttributes::default(),
                vec![vec![header(1, "", "a")]],
            )],
            " 1. \n\n    a\n",
        ),
        (
            vec![Block::DefinitionList(vec![(
                vec![Inline::Str("t".into())],
                vec![vec![header(1, "", "a")]],
            )])],
            " t :: \n\n      a\n",
        ),
        (
            vec![Block::BulletList(vec![vec![header(1, "i", "a")]])],
            " - \n\n   #i\n   a\n",
        ),
        (
            vec![
                Block::BulletList(vec![vec![header(1, "", "a")]]),
                header(1, "", "b"),
            ],
            " - \n\n   a\n\n* b\n",
        ),
        (
            vec![Block::BlockQuote(vec![header(1, "", "a")])],
            "<quote>\n\n* a\n</quote>\n",
        ),
    ];
    for (blocks, expected) in cases {
        assert_eq!(write(blocks)?, expected);
    }
    Ok(())
}
