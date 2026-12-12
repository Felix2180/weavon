//! Checks how the Texinfo writer writes a header below level 4 that is empty
//! or holds only code.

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
    let body = text
        .strip_prefix("@node Top\n@top Top\n")
        .ok_or("Missing top node.")?;
    Ok(body.strip_prefix('\n').unwrap_or(body).to_string())
}

fn header(level: i64, items: Vec<Inline>) -> Block {
    Block::header(level, Attr::default(), items)
}

fn para(text: &str) -> Block {
    Block::Para(vec![Inline::Str(text.into())])
}

#[test]
fn texinfo_writer_writes_an_empty_deep_header_as_an_example_like_pandoc() -> TestResult {
    let empty = "@example\n@end example\n";
    let code = Inline::Code(Box::new((Attr::default(), "x".into())));
    let cases = [
        (vec![header(7, vec![])], empty.to_string()),
        (vec![header(5, vec![])], empty.into()),
        (vec![header(7, vec![]), para("b")], format!("{empty}b\n")),
        (
            vec![header(7, vec![code])],
            "@example\nx\n@end example\n".into(),
        ),
        (vec![header(7, vec![Inline::LineBreak])], empty.into()),
        (
            vec![Block::BlockQuote(vec![header(7, vec![])])],
            format!("@quotation\n{empty}@end quotation\n"),
        ),
        (
            vec![Block::BulletList(vec![vec![header(7, vec![])]])],
            format!("@itemize\n@item\n{empty}@end itemize\n"),
        ),
        (vec![header(7, vec![Inline::Str("a".into())])], "a\n".into()),
    ];
    for (blocks, expected) in cases {
        assert_eq!(write(blocks)?, expected);
    }
    Ok(())
}
