//! Checks the empty line that the Texinfo writer writes before a code block.

use weavon_ast::{Attr, Block, Inline, Meta, Pandoc};
use weavon_core::{Context, Output, WriterOptions};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn write(blocks: Vec<Block>) -> TestResult<String> {
    let doc = Pandoc {
        meta: Meta::default(),
        blocks,
    };
    let writer = weavon_tail_writers::writer("texinfo").ok_or("Missing writer.")?;
    let Output::Text(mut text) =
        writer.write(&doc, &WriterOptions::default(), &mut Context::pure())?
    else {
        return Err("Expected text output.".into());
    };
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let text = text.to_string();
    Ok(text
        .strip_prefix("@node Top\n@top Top\n\n")
        .unwrap_or(&text)
        .to_owned())
}

fn code(text: &str) -> Block {
    Block::CodeBlock(Box::new((Attr::default(), text.into())))
}

#[test]
fn texinfo_writer_writes_an_empty_line_before_a_code_block_like_pandoc() -> TestResult {
    let plain = |text: &str| Block::Plain(vec![Inline::Str(text.into())]);
    let para = |text: &str| Block::Para(vec![Inline::Str(text.into())]);
    let cases = [
        (
            vec![Block::BulletList(vec![vec![code("x")]])],
            "@itemize\n@item\n\n@verbatim\nx\n@end verbatim\n\n@end itemize\n",
        ),
        (
            vec![Block::BulletList(vec![vec![plain("a"), code("x")]])],
            "@itemize\n@item\na\n\n@verbatim\nx\n@end verbatim\n\n@end itemize\n",
        ),
        (
            vec![Block::BulletList(vec![vec![code("x"), para("a")]])],
            "@itemize\n@item\n\n@verbatim\nx\n@end verbatim\n\na\n\n@end itemize\n",
        ),
        (
            vec![Block::BulletList(vec![vec![code("x")], vec![plain("b")]])],
            "@itemize\n@item\n\n@verbatim\nx\n@end verbatim\n\n@item\nb\n@end itemize\n",
        ),
        (
            vec![Block::BlockQuote(vec![code("x"), para("a")])],
            "@quotation\n\n@verbatim\nx\n@end verbatim\n\na\n@end quotation\n",
        ),
        (vec![code("x")], "@verbatim\nx\n@end verbatim\n"),
        (
            vec![para("a"), code("x")],
            "a\n\n@verbatim\nx\n@end verbatim\n",
        ),
        (
            vec![plain("a"), code("x")],
            "a\n\n@verbatim\nx\n@end verbatim\n",
        ),
        (
            vec![
                Block::LineBlock(vec![vec![Inline::Str("a".into())]]),
                code("x"),
            ],
            "a\n\n@verbatim\nx\n@end verbatim\n",
        ),
    ];
    for (blocks, expected) in cases {
        assert_eq!(write(blocks)?, expected);
    }
    Ok(())
}
