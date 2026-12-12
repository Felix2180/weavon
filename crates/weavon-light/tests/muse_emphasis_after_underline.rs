//! Checks how the Muse writer writes emphasis right after underlined text.

use weavon_ast::{Block, Inline, Meta, Pandoc};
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

#[test]
fn muse_writer_writes_emphasis_tags_after_underline_like_pandoc() -> TestResult {
    let s = |text: &str| Inline::Str(text.into());
    let u = |xs: Vec<Inline>| Inline::Underline(xs);
    let em = |xs: Vec<Inline>| Inline::Emph(xs);
    let cases = [
        (vec![u(vec![s("a")]), em(vec![s("b")])], "_a_<em>b</em>\n"),
        (
            vec![u(vec![s("a")]), Inline::Strong(vec![s("b")])],
            "_a_<strong>b</strong>\n",
        ),
        (
            vec![u(vec![s("a")]), Inline::SmallCaps(vec![s("b")])],
            "_a_<em>b</em>\n",
        ),
        (
            vec![u(vec![em(vec![s("a")])]), em(vec![s("b")])],
            "_*a*_<em>b</em>\n",
        ),
        (
            vec![s("x"), u(vec![s("a")]), em(vec![s("b")])],
            "x_a_<em>b</em>\n",
        ),
        (
            vec![u(vec![s("a")]), s(""), em(vec![s("b")])],
            "_a_<em>b</em>\n",
        ),
        (vec![u(vec![]), em(vec![s("b")])], "__*b*\n"),
        (
            vec![u(vec![s("a")]), Inline::Space, em(vec![s("b")])],
            "_a_ *b*\n",
        ),
        (vec![em(vec![s("a")]), u(vec![s("b")])], "*a*_b_\n"),
        (
            vec![Inline::Strikeout(vec![s("a")]), em(vec![s("b")])],
            "<del>a</del>*b*\n",
        ),
    ];
    for (xs, expected) in cases {
        assert_eq!(write(xs)?, expected);
    }
    Ok(())
}
