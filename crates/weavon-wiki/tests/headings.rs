//! Checks the heading marks of the MediaWiki and DokuWiki writers.

use weavon_ast::{Attr, Block, Inline, Meta, Pandoc};
use weavon_core::{Context, Output, WriterOptions};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn write(format: &str, blocks: Vec<Block>) -> TestResult<String> {
    let doc = Pandoc {
        meta: Meta::default(),
        blocks,
    };
    let writer = weavon_wiki::writer(format).ok_or("Missing writer.")?;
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

fn header(level: i64, id: &str) -> Block {
    Block::header(
        level,
        Attr::new(id, vec![], vec![]),
        vec![Inline::Str("a".into())],
    )
}

#[test]
fn wiki_writers_write_heading_marks_for_any_level_like_pandoc() -> TestResult {
    let para = || Block::Para(vec![Inline::Str("b".into())]);
    let cases = [
        ("mediawiki", vec![header(6, "")], "====== a ======\n"),
        ("mediawiki", vec![header(7, "")], "======= a =======\n"),
        ("mediawiki", vec![header(0, "")], "a\n"),
        ("mediawiki", vec![header(-5, "")], "a\n"),
        ("mediawiki", vec![header(0, ""), para()], "a\n\nb\n"),
        (
            "mediawiki",
            vec![header(0, "i")],
            "<span id=\"i\"></span>\na\n",
        ),
        (
            "mediawiki",
            vec![header(7, "i")],
            "<span id=\"i\"></span>\n======= a =======\n",
        ),
        ("dokuwiki", vec![header(6, "")], "= a =\n"),
        ("dokuwiki", vec![header(1, "")], "====== a ======\n"),
        ("dokuwiki", vec![header(0, "")], "======= a =======\n"),
        (
            "dokuwiki",
            vec![header(-5, "")],
            "============ a ============\n",
        ),
        ("dokuwiki", vec![header(7, "")], " a \n"),
        ("dokuwiki", vec![header(100, "")], " a \n"),
    ];
    for (format, blocks, expected) in cases {
        assert_eq!(write(format, blocks)?, expected, "{format}");
    }
    Ok(())
}

#[test]
fn deep_heading_marks_count_against_the_output_limit() {
    assert!(write("mediawiki", vec![header(i64::MAX, "")]).is_err());
    assert!(write("dokuwiki", vec![header(i64::MIN, "")]).is_err());
}
