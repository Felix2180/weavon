//! Checks the heading markers of the Muse and Haddock writers.

use weavon_ast::{Attr, Block, Inline, Meta, Pandoc};
use weavon_core::{Context, WriterOptions};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn write(format: &str, block: Block) -> TestResult<String> {
    let doc = Pandoc {
        meta: Meta::default(),
        blocks: vec![block],
    };
    let writer = weavon_light::writer(format).ok_or("Missing writer.")?;
    let output = writer.write(&doc, &WriterOptions::default(), &mut Context::pure())?;
    Ok(String::from_utf8(output.into_bytes())?)
}

fn header(level: i64, id: &str) -> Block {
    Block::header(
        level,
        Attr::new(id, vec![], vec![]),
        vec![Inline::Str("a".into())],
    )
}

#[test]
fn muse_and_haddock_repeat_heading_markers_for_any_level_like_pandoc() -> TestResult {
    let cases = [
        ("muse", header(6, ""), "****** a\n"),
        ("muse", header(7, ""), "******* a\n"),
        ("muse", header(12, ""), "************ a\n"),
        ("muse", header(0, ""), " a\n"),
        ("muse", header(-1, ""), " a\n"),
        ("muse", header(7, "i"), "#i\n******* a\n"),
        ("haddock", header(6, ""), "====== a\n"),
        ("haddock", header(7, ""), "======= a\n"),
        ("haddock", header(12, ""), "============ a\n"),
        ("haddock", header(0, ""), " a\n"),
        ("haddock", header(7, "i"), "======= a\n#i#\n"),
    ];
    for (format, block, expected) in cases {
        assert_eq!(write(format, block)?, expected, "{format}");
    }
    Ok(())
}

#[test]
fn deep_heading_markers_count_against_the_output_limit() {
    for format in ["muse", "haddock"] {
        assert!(write(format, header(i64::MAX, "")).is_err(), "{format}");
    }
}
