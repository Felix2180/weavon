//! Checks when the Muse writer writes code as a `<code>` tag next to other
//! text.

use weavon_ast::{Attr, Block, Inline, Meta, Pandoc};
use weavon_core::{Context, WriterOptions};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn write(xs: Vec<Inline>) -> TestResult<String> {
    let doc = Pandoc {
        meta: Meta::default(),
        blocks: vec![Block::Para(xs)],
    };
    let writer = weavon_light::writer("muse").ok_or("Missing writer.")?;
    let output = writer.write(&doc, &WriterOptions::default(), &mut Context::pure())?;
    let mut text = String::from_utf8(output.into_bytes())?;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text)
}

fn code(text: &str) -> Inline {
    Inline::Code(Box::new((Attr::default(), text.into())))
}

fn s(text: &str) -> Inline {
    Inline::Str(text.into())
}

#[test]
fn muse_writer_writes_a_code_tag_next_to_a_word_like_pandoc() -> TestResult {
    let cases = [
        (vec![code("x"), s("a")], "<code>x</code>a\n"),
        (vec![s("a"), code("x")], "a<code>x</code>\n"),
        (vec![s("a"), code("x"), s("b")], "a<code>x</code>b\n"),
        (vec![code("x"), s("1")], "<code>x</code>1\n"),
        (vec![s("é"), code("x")], "é<code>x</code>\n"),
        (vec![s("a"), s(""), code("x")], "a<code>x</code>\n"),
        (vec![s("a"), code("x"), code("y")], "a<code>xy</code>\n"),
        (
            vec![code("x"), s("*a")],
            "<code>x</code><verbatim>*a</verbatim>\n",
        ),
        (
            vec![Inline::Emph(vec![s("b")]), code("x")],
            "*b*<code>x</code>\n",
        ),
        (
            vec![Inline::Strong(vec![s("b")]), code("x")],
            "**b**<code>x</code>\n",
        ),
        (
            vec![Inline::Underline(vec![s("b")]), code("x")],
            "_b_<code>x</code>\n",
        ),
        (
            vec![code("x"), Inline::Emph(vec![s("b")]), code("y")],
            "=x=*b*<code>y</code>\n",
        ),
        (
            vec![Inline::Emph(vec![s("a"), code("x")])],
            "*a<code>x</code>*\n",
        ),
        (vec![s("."), code("x")], ".=x=\n"),
        (vec![code("x"), s(".")], "=x=.\n"),
        (vec![s("a"), Inline::Space, code("x")], "a =x=\n"),
        (vec![s("a*"), code("x")], "<verbatim>a*</verbatim>=x=\n"),
        (vec![code("x"), Inline::Emph(vec![s("b")])], "=x=*b*\n"),
    ];
    for (xs, expected) in cases {
        assert_eq!(write(xs)?, expected);
    }
    Ok(())
}
