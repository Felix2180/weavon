//! Checks how the Muse writer writes raw blocks, including raw Muse.

use weavon_ast::{Block, Format, Inline, Meta, Pandoc};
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

fn raw(format: &str, text: &str) -> Block {
    Block::raw_block(Format(format.into()), text.into())
}

fn para(text: &str) -> Block {
    Block::Para(vec![Inline::Str(text.into())])
}

#[test]
fn muse_writer_wraps_every_raw_block_in_a_literal_tag_like_pandoc() -> TestResult {
    let cases = [
        (
            vec![raw("muse", "x")],
            "<literal style=\"muse\">\nx\n</literal>\n",
        ),
        (
            vec![raw("muse", "x"), para("b")],
            "<literal style=\"muse\">\nx\n</literal>\n\nb\n",
        ),
        (
            vec![raw("muse", "x\ny")],
            "<literal style=\"muse\">\nx\ny\n</literal>\n",
        ),
        (
            vec![raw("muse", "x\n\n")],
            "<literal style=\"muse\">\nx\n\n</literal>\n",
        ),
        (
            vec![raw("muse", "")],
            "<literal style=\"muse\">\n</literal>\n",
        ),
        (
            vec![raw("html", "")],
            "<literal style=\"html\">\n</literal>\n",
        ),
        (
            vec![raw("html", "x\n\n")],
            "<literal style=\"html\">\nx\n\n</literal>\n",
        ),
        (
            vec![Block::BlockQuote(vec![raw("muse", "x")])],
            "<quote>\n\n<literal style=\"muse\">\nx\n</literal>\n</quote>\n",
        ),
        (
            vec![Block::BulletList(vec![vec![raw("muse", "x")]])],
            " - \n\n   <literal style=\"muse\">\n   x\n   </literal>\n",
        ),
        (
            vec![raw("html", "x")],
            "<literal style=\"html\">\nx\n</literal>\n",
        ),
    ];
    for (blocks, expected) in cases {
        assert_eq!(write(blocks)?, expected);
    }
    Ok(())
}
