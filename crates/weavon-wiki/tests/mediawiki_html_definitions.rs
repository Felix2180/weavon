//! Checks when the MediaWiki writer writes a definition list as HTML.

use weavon_ast::{
    Attr, Block, Format, Inline, ListAttributes, ListNumberDelim, ListNumberStyle, Meta, Pandoc,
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

fn plain(text: &str) -> Block {
    Block::Plain(vec![Inline::Str(text.into())])
}

fn code(text: &str) -> Block {
    Block::CodeBlock(Box::new((Attr::default(), text.into())))
}

fn definitions(terms: Vec<(&str, Vec<Vec<Block>>)>) -> Vec<Block> {
    vec![Block::DefinitionList(
        terms
            .into_iter()
            .map(|(term, defs)| (vec![Inline::Str(term.into())], defs))
            .collect(),
    )]
}

#[test]
fn mediawiki_writer_writes_html_definitions_for_blocks_wiki_markup_cannot_hold_like_pandoc()
-> TestResult {
    let cases = [
        (
            definitions(vec![("t", vec![vec![code("x")]])]),
            "<dl>\n<dt>t</dt>\n<dd><pre>x</pre></dd></dl>\n",
        ),
        (
            definitions(vec![(
                "t",
                vec![vec![Block::raw_block(
                    Format("html".into()),
                    "<b>x</b>".into(),
                )]],
            )]),
            "<dl>\n<dt>t</dt>\n<dd><b>x</b></dd></dl>\n",
        ),
        (
            definitions(vec![
                ("t", vec![vec![plain("a")]]),
                ("u", vec![vec![code("x")]]),
            ]),
            "<dl>\n<dt>t</dt>\n<dd>a</dd>\n<dt>u</dt>\n<dd><pre>x</pre></dd></dl>\n",
        ),
        (
            definitions(vec![("t", vec![vec![plain("a")], vec![code("x")]])]),
            "<dl>\n<dt>t</dt>\n<dd>a</dd>\n<dd><pre>x</pre></dd></dl>\n",
        ),
        (
            definitions(vec![(
                "t",
                vec![vec![Block::BulletList(vec![vec![code("x")]])]],
            )]),
            "<dl>\n<dt>t</dt>\n<dd><ul>\n<li><pre>x</pre></li></ul></dd></dl>\n",
        ),
        (
            definitions(vec![(
                "t",
                vec![vec![Block::ordered_list(
                    ListAttributes {
                        start: 2,
                        style: ListNumberStyle::DefaultStyle,
                        delim: ListNumberDelim::DefaultDelim,
                    },
                    vec![vec![plain("a")]],
                )]],
            )]),
            "<dl>\n<dt>t</dt>\n<dd><ol start=\"2\">\n<li>a</li></ol></dd></dl>\n",
        ),
        (
            definitions(vec![("t", vec![vec![plain("a")], vec![plain("b")]])]),
            "; t\n: a\n: b\n",
        ),
        (
            definitions(vec![(
                "t",
                vec![vec![Block::BulletList(vec![vec![plain("a")]])]],
            )]),
            "; t\n: ;* a\n",
        ),
        (
            definitions(vec![(
                "t",
                vec![vec![plain("a"), Block::BulletList(vec![vec![plain("b")]])]],
            )]),
            "; t\n: a\n;* b\n",
        ),
        (definitions(vec![("t", vec![vec![]])]), "; t\n: \n"),
    ];
    for (blocks, expected) in cases {
        assert_eq!(write(blocks)?, expected);
    }
    Ok(())
}
