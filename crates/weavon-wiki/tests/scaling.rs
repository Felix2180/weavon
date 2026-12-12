//! Checks runtime growth for inputs with unmatched wiki delimiters.

#![allow(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a failed step stops the test with a panic"
)]

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use weavon_ast::Pandoc;
use weavon_core::{Context, Reader, ReaderOptions, Sources};

static TIMING_LOCK: Mutex<()> = Mutex::new(());

fn read(format: &str, input: &str) -> Pandoc {
    let Some(Reader::Text(reader)) = weavon_wiki::reader(format) else {
        panic!("missing wiki reader");
    };
    // The CLI reads with a nesting limit of 16 384, far above the default.
    let mut context = Context::pure();
    context.limits.max_nesting_depth = 4_096;
    reader
        .read(
            &Sources::from_text(input),
            &ReaderOptions::default(),
            &mut context,
        )
        .unwrap()
}

fn elapsed(format: &str, input: &str) -> Duration {
    let start = Instant::now();
    std::hint::black_box(read(format, input));
    start.elapsed()
}

fn assert_scales(format: &str, unit: &str, repeats: usize) {
    assert_linear(
        format,
        unit,
        &unit.repeat(repeats),
        &unit.repeat(4 * repeats),
    );
}

fn assert_linear(format: &str, label: &str, small: &str, large: &str) {
    assert!(
        !read(format, large).blocks.is_empty(),
        "{format} {label:?}: no blocks"
    );
    if std::env::var_os("WEAVON_TIMING").is_some() {
        let _guard = TIMING_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut reference = Duration::MAX;
        let mut test = Duration::MAX;
        for _ in 0..3 {
            reference = reference.min(elapsed(format, small));
            test = test.min(elapsed(format, large));
        }
        assert!(
            test < reference * 9 + Duration::from_millis(150),
            "{format} {label:?}: {reference:?} and {test:?}"
        );
    }
}

#[test]
fn unmatched_delimiter_scan_scales_with_input_size() {
    for (format, unit) in [
        ("mediawiki", "{{open "),
        ("mediawiki", "''' '' ''''' "),
        ("mediawiki", "[[open "),
        ("mediawiki", "{|\n"),
        ("creole", "{{{literal "),
        ("dokuwiki", "((note "),
        ("jira", "[open "),
    ] {
        assert_scales(format, unit, 8_000);
    }
}

#[test]
fn additional_readers_scan_unmatched_delimiters_once() {
    for (format, unit) in [
        ("tikiwiki", "((open "),
        ("twiki", "%MACRO{open "),
        ("twiki", "._x_"),
        ("twiki", "-_x_"),
        ("twiki", "+_x_"),
        ("twiki", "@_x_"),
        ("vimwiki", "{{$\n"),
    ] {
        assert_scales(format, unit, 2_000);
    }
}

#[test]
fn nested_table_cells_scale_with_input_size() {
    let nested = |depth: usize, words: usize| {
        format!(
            "{}{}{}",
            "{|\n|\n".repeat(depth),
            "x ".repeat(words),
            "\n|}".repeat(depth)
        )
    };
    let (small, large) = (nested(250, 5_000), nested(1_000, 20_000));
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || assert_linear("mediawiki", "nested tables", &small, &large))
        .unwrap()
        .join()
        .unwrap();
}
