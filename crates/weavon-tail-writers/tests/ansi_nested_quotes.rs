//! Checks the ANSI writer on nested quotes: the output and the time for a
//! deep nesting.

use weavon_ast::{Attr, Block, Inline, Meta, Pandoc};
use weavon_core::{Context, Output, WriterOptions};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Wraps a block in one level of nesting.
type Level = fn(Block) -> Block;

fn write(blocks: Vec<Block>) -> TestResult<String> {
    let doc = Pandoc {
        meta: Meta::default(),
        blocks,
    };
    let mut context = Context::pure();
    context.limits.max_nesting_depth = 16_384;
    let writer = weavon_tail_writers::writer("ansi").ok_or("Missing writer.")?;
    let Output::Text(text) = writer.write(&doc, &WriterOptions::default(), &mut context)? else {
        return Err("Expected text output.".into());
    };
    Ok(text.to_string())
}

fn para(text: &str) -> Block {
    Block::Para(vec![Inline::Str(text.into())])
}

fn quote(blocks: Vec<Block>) -> Block {
    Block::BlockQuote(blocks)
}

fn div(blocks: Vec<Block>) -> Block {
    Block::Div(Box::new((Attr::default(), blocks)))
}

#[test]
fn nested_quotes_write_in_time_linear_in_the_depth() {
    let timed = |depth: usize, level: Level| {
        let nested = (0..depth).fold(para("x"), |block, _| level(block));
        let started = std::time::Instant::now();
        let text = write(vec![nested]).unwrap();
        let elapsed = started.elapsed().as_secs_f64();
        assert!(text.starts_with(&format!("{}x\n", "│ ".repeat(depth))));
        elapsed
    };
    let levels: [(&str, Level); 2] = [
        ("quote", |block| quote(vec![block])),
        ("quote with a div", |block| quote(vec![div(vec![block])])),
    ];
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            for (name, level) in levels {
                let (small, large) = (timed(500, level), timed(2_000, level));
                if std::env::var_os("WEAVON_TIMING").is_some() {
                    assert!(
                        large < small * 9.0 + 0.15,
                        "{name}: {small:.3}s then {large:.3}s"
                    );
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_last_block_that_writes_nothing_leaves_no_blank_line_in_a_quote() -> TestResult {
    let expected = write(vec![quote(vec![para("a")])])?;
    for last in [quote(vec![]), div(vec![]), quote(vec![div(vec![])])] {
        assert_eq!(write(vec![quote(vec![para("a"), last])])?, expected);
    }
    Ok(())
}
