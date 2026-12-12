//! Checks the style of an HTML ordered list that the MediaWiki writer writes
//! for a list with the default number style.

use weavon_ast::{
    Attr, Block, Inline, ListAttributes, ListNumberDelim, ListNumberStyle, Meta, Pandoc,
};
use weavon_core::{Context, Output, WriterOptions};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn write(blocks: Vec<Block>) -> TestResult<String> {
    let doc = Pandoc {
        meta: Meta::default(),
        blocks,
    };
    let writer = weavon_wiki::writer("mediawiki").ok_or("Missing writer.")?;
    let Output::Text(mut text) =
        writer.write(&doc, &WriterOptions::default(), &mut Context::pure())?
    else {
        return Err("Expected text output.".into());
    };
    if !text.ends_with('\n') {
        text.push('\n');
    }
    Ok(text.to_string())
}

fn code(text: &str) -> Block {
    Block::CodeBlock(Box::new((Attr::default(), text.into())))
}

fn plain(text: &str) -> Block {
    Block::Plain(vec![Inline::Str(text.into())])
}

fn ordered(start: i64, style: ListNumberStyle, items: Vec<Vec<Block>>) -> Block {
    Block::ordered_list(
        ListAttributes {
            start,
            style,
            delim: ListNumberDelim::DefaultDelim,
        },
        items,
    )
}

#[test]
fn mediawiki_writer_writes_no_style_for_a_default_style_html_list_like_pandoc() -> TestResult {
    use ListNumberStyle::{Decimal, DefaultStyle};
    let cases = [
        (
            vec![ordered(1, DefaultStyle, vec![vec![code("x")]])],
            "<ol>\n<li><pre>x</pre></li></ol>\n",
        ),
        (
            vec![ordered(1, DefaultStyle, vec![vec![plain("a"), code("x")]])],
            "<ol>\n<li>a\n<pre>x</pre></li></ol>\n",
        ),
        (
            vec![ordered(2, DefaultStyle, vec![vec![code("x")]])],
            "<ol start=\"2\">\n<li><pre>x</pre></li></ol>\n",
        ),
        (
            vec![ordered(
                1,
                DefaultStyle,
                vec![vec![plain("a")], vec![code("x")]],
            )],
            "<ol>\n<li>a</li>\n<li><pre>x</pre></li></ol>\n",
        ),
        (
            vec![Block::BulletList(vec![vec![
                plain("a"),
                ordered(1, DefaultStyle, vec![vec![code("x")]]),
            ]])],
            "<ul>\n<li>a\n<ol>\n<li><pre>x</pre></li></ol></li></ul>\n",
        ),
        (
            vec![ordered(1, Decimal, vec![vec![code("x")]])],
            "<ol style=\"list-style-type: decimal;\">\n<li><pre>x</pre></li></ol>\n",
        ),
        (
            vec![ordered(1, DefaultStyle, vec![vec![plain("a"), plain("b")]])],
            "<ol>\n<li>a\nb</li></ol>\n",
        ),
    ];
    for (blocks, expected) in cases {
        assert_eq!(write(blocks)?, expected);
    }
    Ok(())
}
