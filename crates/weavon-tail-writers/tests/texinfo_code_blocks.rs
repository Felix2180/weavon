//! Checks the lines that the Texinfo writer writes at the end of a code block.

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
fn texinfo_writer_writes_no_extra_line_at_the_end_of_a_code_block_like_pandoc() -> TestResult {
    let para = |text: &str| Block::Para(vec![Inline::Str(text.into())]);
    let cases = [
        (vec![code("")], "@verbatim\n@end verbatim\n"),
        (vec![code("\n")], "@verbatim\n@end verbatim\n"),
        (vec![code("\n\n")], "@verbatim\n\n@end verbatim\n"),
        (vec![code("\n\n\n")], "@verbatim\n\n\n@end verbatim\n"),
        (vec![code("x\n\n")], "@verbatim\nx\n@end verbatim\n"),
        (vec![code("x\n\n\n")], "@verbatim\nx\n\n@end verbatim\n"),
        (
            vec![para("a"), code(""), para("b")],
            "a\n\n@verbatim\n@end verbatim\n\nb\n",
        ),
        (vec![code("x")], "@verbatim\nx\n@end verbatim\n"),
        (vec![code("x\n")], "@verbatim\nx\n@end verbatim\n"),
        (vec![code("\nx")], "@verbatim\n\nx\n@end verbatim\n"),
        (vec![code("a\n\nb")], "@verbatim\na\n\nb\n@end verbatim\n"),
        (vec![code(" \n")], "@verbatim\n \n@end verbatim\n"),
    ];
    for (blocks, expected) in cases {
        assert_eq!(write(blocks)?, expected);
    }
    Ok(())
}
