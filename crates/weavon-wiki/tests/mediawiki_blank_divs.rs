//! Checks how the MediaWiki writer writes a div whose blocks write nothing.

use weavon_ast::{Attr, Block, Format, Inline, Meta, Pandoc};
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

fn div(blocks: Vec<Block>) -> Block {
    Block::Div(Box::new((Attr::default(), blocks)))
}

fn raw(format: &str, text: &str) -> Block {
    Block::raw_block(Format(format.into()), text.into())
}

#[test]
fn mediawiki_writer_writes_no_line_inside_a_div_of_blank_blocks_like_pandoc() -> TestResult {
    let cases = [
        (vec![div(vec![Block::Plain(vec![])])], "<div>\n</div>\n"),
        (
            vec![div(vec![Block::Plain(vec![]), Block::Plain(vec![])])],
            "<div>\n</div>\n",
        ),
        (
            vec![div(vec![Block::Plain(vec![Inline::Str("".into())])])],
            "<div>\n</div>\n",
        ),
        (vec![div(vec![raw("html", "")])], "<div>\n</div>\n"),
        (vec![div(vec![raw("latex", "x")])], "<div>\n</div>\n"),
        (vec![div(vec![raw("mediawiki", "")])], "<div>\n</div>\n"),
        (vec![div(vec![raw("mediawiki", "x")])], "<div>\nx\n</div>\n"),
        (vec![div(vec![Block::Para(vec![])])], "<div>\n\n</div>\n"),
        (
            vec![div(vec![Block::BulletList(vec![])])],
            "<div>\n\n</div>\n",
        ),
        (vec![div(vec![])], "<div>\n</div>\n"),
    ];
    for (blocks, expected) in cases {
        assert_eq!(write(blocks)?, expected);
    }
    Ok(())
}
