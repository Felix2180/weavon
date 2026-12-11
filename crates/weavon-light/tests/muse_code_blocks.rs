//! Checks how the Muse writer writes an empty code block.

use weavon_ast::{Attr, Block, Inline, Meta, Pandoc};
use weavon_core::{Context, WriterOptions};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn write(format: &str, blocks: Vec<Block>) -> TestResult<String> {
    let doc = Pandoc {
        meta: Meta::default(),
        blocks,
    };
    let writer = weavon_light::writer(format).ok_or("Missing writer.")?;
    let output = writer.write(&doc, &WriterOptions::default(), &mut Context::pure())?;
    let mut text = String::from_utf8(output.into_bytes())?;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

fn code(classes: &[&str], text: &str) -> Block {
    let classes = classes.iter().map(|class| (*class).into()).collect();
    Block::CodeBlock(Box::new((Attr::new("", classes, vec![]), text.into())))
}

#[test]
fn muse_writer_writes_no_line_inside_an_empty_code_block_like_pandoc() -> TestResult {
    let para = |text: &str| Block::Para(vec![Inline::Str(text.into())]);
    let cases = [
        ("muse", vec![code(&[], "")], "<example>\n</example>\n"),
        (
            "muse",
            vec![code(&["haskell"], "")],
            "<example>\n</example>\n",
        ),
        (
            "muse",
            vec![para("a"), code(&[], ""), para("b")],
            "a\n\n<example>\n</example>\n\nb\n",
        ),
        (
            "muse",
            vec![Block::BulletList(vec![vec![code(&[], "")]])],
            " - <example>\n   </example>\n",
        ),
        (
            "muse",
            vec![Block::BlockQuote(vec![code(&[], "")])],
            "<quote>\n<example>\n</example>\n</quote>\n",
        ),
        ("muse", vec![code(&[], "\n")], "<example>\n\n</example>\n"),
        ("muse", vec![code(&[], "x")], "<example>\nx\n</example>\n"),
        ("t2t", vec![code(&[], "")], "```\n\n```\n"),
    ];
    for (format, blocks, expected) in cases {
        assert_eq!(write(format, blocks)?, expected);
    }
    Ok(())
}
