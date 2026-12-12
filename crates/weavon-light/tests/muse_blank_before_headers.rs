//! Checks the empty line that the Muse writer writes before a header.

use weavon_ast::{Attr, Block, Inline, Meta, Pandoc};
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

fn header(level: i64, text: &str) -> Block {
    Block::header(level, Attr::default(), vec![Inline::Str(text.into())])
}

fn plain(text: &str) -> Block {
    Block::Plain(vec![Inline::Str(text.into())])
}

fn para(text: &str) -> Block {
    Block::Para(vec![Inline::Str(text.into())])
}

#[test]
fn muse_writer_writes_an_empty_line_before_a_header_like_pandoc() -> TestResult {
    let quote = Block::BlockQuote;
    let cases = [
        (
            vec![quote(vec![header(1, "a")])],
            "<quote>\n\n* a\n</quote>\n",
        ),
        (
            vec![quote(vec![header(2, "a"), para("b")])],
            "<quote>\n\n** a\n\nb\n</quote>\n",
        ),
        (vec![plain("a"), header(1, "b")], "a\n\n* b\n"),
        (vec![plain("a"), header(3, "b")], "a\n\n*** b\n"),
        (
            vec![quote(vec![plain("a"), header(1, "b")])],
            "<quote>\na\n\n* b\n</quote>\n",
        ),
        (
            vec![quote(vec![Block::Div(Box::new((
                Attr::default(),
                vec![header(1, "a")],
            )))])],
            "<quote>\n\n* a\n</quote>\n",
        ),
        (vec![header(1, "a")], "* a\n"),
        (vec![para("a"), header(1, "b")], "a\n\n* b\n"),
        (vec![header(1, "a"), header(1, "b")], "* a\n\n* b\n"),
    ];
    for (blocks, expected) in cases {
        assert_eq!(write(blocks)?, expected);
    }
    Ok(())
}
