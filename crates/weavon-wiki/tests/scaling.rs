//! Checks runtime growth for inputs with unmatched wiki delimiters.

#![allow(
    clippy::panic,
    clippy::unwrap_used,
    reason = "the test helpers stop the test with a panic on a failure"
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
    reader
        .read(
            &Sources::from_text(input),
            &ReaderOptions::default(),
            &mut Context::pure(),
        )
        .unwrap()
}

fn elapsed(format: &str, input: &str) -> Duration {
    let start = Instant::now();
    std::hint::black_box(read(format, input));
    start.elapsed()
}

/// Reads the unit `repeats` times and `4 * repeats` times. The large input
/// must give a document. With `WEAVON_TIMING`, the large read must also take
/// less than 9 times the small read.
fn assert_scales(format: &str, unit: &str, repeats: usize) {
    let small = unit.repeat(repeats);
    let large = unit.repeat(4 * repeats);
    assert!(
        !read(format, &large).blocks.is_empty(),
        "{format} {unit:?}: no blocks"
    );
    if std::env::var_os("WEAVON_TIMING").is_some() {
        let _guard = TIMING_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut reference = Duration::MAX;
        let mut test = Duration::MAX;
        for _ in 0..3 {
            reference = reference.min(elapsed(format, &small));
            test = test.min(elapsed(format, &large));
        }
        assert!(
            test < reference * 9 + Duration::from_millis(150),
            "{format} {unit:?}: {reference:?} and {test:?}"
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
