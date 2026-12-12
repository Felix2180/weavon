//! Checks how the Muse writer writes a span without attributes.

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

fn span(xs: Vec<Inline>) -> Inline {
    Inline::Span(Box::new((Attr::default(), xs)))
}

fn s(text: &str) -> Inline {
    Inline::Str(text.into())
}

#[test]
fn muse_writer_writes_a_class_tag_for_a_span_without_attributes_like_pandoc() -> TestResult {
    let para = |xs: Vec<Inline>| vec![Block::Para(xs)];
    let cases = [
        (para(vec![span(vec![s("a")])]), "<class>a</class>\n"),
        (
            para(vec![span(vec![s("a")]), Inline::Emph(vec![s("b")])]),
            "<class>a</class>*b*\n",
        ),
        (
            para(vec![
                s("x"),
                Inline::Space,
                span(vec![s("a")]),
                Inline::Space,
                s("y"),
            ]),
            "x <class>a</class> y\n",
        ),
        (para(vec![span(vec![])]), "<class></class>\n"),
        (
            para(vec![span(vec![Inline::Emph(vec![s("a")])])]),
            "<class>*a*</class>\n",
        ),
        (
            vec![Block::Plain(vec![span(vec![s("a")])])],
            "<class>a</class>\n",
        ),
        (
            vec![Block::header(1, Attr::default(), vec![span(vec![s("a")])])],
            "* <class>a</class>\n",
        ),
        (
            para(vec![Inline::Span(Box::new((
                Attr {
                    classes: vec!["c".into()],
                    ..Attr::default()
                },
                vec![s("a")],
            )))]),
            "<class name=\"c\">a</class>\n",
        ),
    ];
    for (blocks, expected) in cases {
        assert_eq!(write(blocks)?, expected);
    }
    Ok(())
}
