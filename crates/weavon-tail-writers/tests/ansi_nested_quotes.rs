//! Checks the time the ANSI writer takes for deeply nested quotes.

use weavon_ast::{Block, Inline, Meta, Pandoc};
use weavon_core::{Context, Output, WriterOptions};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn write(depth: usize) -> TestResult<String> {
    let quote = (0..depth).fold(Block::Para(vec![Inline::Str("x".into())]), |block, _| {
        Block::BlockQuote(vec![block])
    });
    let doc = Pandoc {
        meta: Meta::default(),
        blocks: vec![quote],
    };
    let mut context = Context::pure();
    context.limits.max_nesting_depth = 16_384;
    let writer = weavon_tail_writers::writer("ansi").ok_or("Missing writer.")?;
    let Output::Text(text) = writer.write(&doc, &WriterOptions::default(), &mut context)? else {
        return Err("Expected text output.".into());
    };
    Ok(text.to_string())
}

#[test]
fn nested_quotes_write_in_time_linear_in_the_depth() {
    let timed = |depth: usize| {
        let started = std::time::Instant::now();
        let text = write(depth).unwrap();
        let elapsed = started.elapsed().as_secs_f64();
        assert!(text.starts_with(&format!("{}x\n", "│ ".repeat(depth))));
        elapsed
    };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let (small, large) = (timed(500), timed(2_000));
            if std::env::var_os("WEAVON_TIMING").is_some() {
                assert!(large < small * 9.0 + 0.15, "{small:.3}s then {large:.3}s");
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
