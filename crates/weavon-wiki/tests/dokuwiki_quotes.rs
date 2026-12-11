//! Checks deeply nested DokuWiki quotes.

#![allow(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed step stops the test with a panic"
)]

use std::time::{Duration, Instant};

use weavon_ast::{Block, Inline, Pandoc};
use weavon_core::{Context, Reader, ReaderOptions, Sources};

fn read(input: &str) -> Pandoc {
    let Some(Reader::Text(reader)) = weavon_wiki::reader("dokuwiki") else {
        panic!("missing wiki reader");
    };
    // The CLI reads with a nesting limit of 16 384, far above the default.
    let mut context = Context::pure();
    context.limits.max_nesting_depth = 16_384;
    reader
        .read(
            &Sources::from_text(input),
            &ReaderOptions::default(),
            &mut context,
        )
        .unwrap()
}

fn quote_depth(doc: &Pandoc) -> usize {
    let mut blocks = &doc.blocks;
    let mut depth = 0;
    while let [Block::BlockQuote(inner)] = blocks.as_slice() {
        blocks = inner;
        depth += 1;
    }
    assert!(
        matches!(blocks.as_slice(), [Block::Plain(text)] if text.as_slice() == [Inline::Str("x".into())]),
        "{blocks:?}"
    );
    depth
}

fn elapsed(input: &str) -> Duration {
    let start = Instant::now();
    std::hint::black_box(read(input));
    start.elapsed()
}

#[test]
fn nested_quotes_read_in_time_linear_in_the_depth() {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            let (small, large) = (
                format!("{} x", ">".repeat(1_000)),
                format!("{} x", ">".repeat(4_000)),
            );
            assert_eq!(quote_depth(&read(&small)), 1_000);
            assert_eq!(
                quote_depth(&read(&format!("{} x", "> ".repeat(1_000)))),
                1_000
            );
            if std::env::var_os("WEAVON_TIMING").is_some() {
                let mut reference = Duration::MAX;
                let mut test = Duration::MAX;
                for _ in 0..3 {
                    reference = reference.min(elapsed(&small));
                    test = test.min(elapsed(&large));
                }
                assert!(
                    test < reference * 9 + Duration::from_millis(150),
                    "{reference:?} and {test:?}"
                );
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
