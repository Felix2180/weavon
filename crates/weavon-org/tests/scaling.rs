//! Checks how parse time grows for malformed delimiters.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use weavon_core::{Context, Error, Reader, ReaderOptions, Result, Sources, default_extensions};

static TIMING_LOCK: Mutex<()> = Mutex::new(());

fn read(input: &str, context: &mut Context) -> Result<weavon_ast::Pandoc> {
    let Some(Reader::Text(reader)) = weavon_org::reader("org") else {
        return Err(Error::App("Missing Org reader.".into()));
    };
    let mut options = ReaderOptions::default();
    options.extensions = default_extensions("org");
    reader.read(&Sources::from_text(input), &options, context)
}

/// Returns the CPU time of this thread for one read of `input`, also when the
/// read fails.
fn cpu_time(input: &str) -> Result<Duration> {
    #[cfg(unix)]
    let clock = || {
        nix::time::ClockId::CLOCK_THREAD_CPUTIME_ID
            .now()
            .map(Duration::from)
            .map_err(|error| Error::App(error.to_string().into()))
    };
    #[cfg(unix)]
    let start = clock()?;
    #[cfg(not(unix))]
    let start = std::time::Instant::now();
    std::hint::black_box(read(input, &mut Context::pure()).is_ok());
    #[cfg(unix)]
    let elapsed = clock()?.saturating_sub(start);
    #[cfg(not(unix))]
    let elapsed = start.elapsed();
    Ok(elapsed)
}

fn assert_scales(input: impl Fn(usize) -> String) -> Result<()> {
    let small_input = input(1_000);
    let large_input = input(4_000);
    assert!(
        !read(&large_input, &mut Context::pure())?.blocks.is_empty(),
        "no blocks for {:?}",
        &large_input[..large_input.len().min(40)]
    );
    if std::env::var_os("WEAVON_TIMING").is_some() {
        let _guard = TIMING_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut small = Duration::MAX;
        let mut large = Duration::MAX;
        for _ in 0..5 {
            small = small.min(cpu_time(&small_input)?);
            large = large.min(cpu_time(&large_input)?);
        }
        assert!(
            large < small * 9 + Duration::from_millis(40) / 3,
            "{small:?} versus {large:?}"
        );
    }
    Ok(())
}

#[test]
fn unmatched_delimiters_scale_with_input_size() -> Result<()> {
    assert_scales(|size| {
        format!(
            "{}{}",
            " *x_ /y_ ~z_ [[ [[ @@ <x <http: [cite/ [fn: ".repeat(size),
            "/bad"
        )
    })
}

#[test]
fn balanced_invalid_citations_scale_with_input_size() -> Result<()> {
    assert_scales(|size| format!("{}@{}", "[cite: ".repeat(size), "]".repeat(size)))?;
    assert_scales(|size| format!("{}@valid; @{}", "[cite: ".repeat(size), "]".repeat(size)))
}

#[test]
fn inline_sources_citations_and_environments_scale_with_input_size() -> Result<()> {
    assert_scales(|size| "src_x[ src_y{ cite citep: ".repeat(size))?;
    assert_scales(|size| format!("{}{{1}}", "src_".repeat(size)))?;
    assert_scales(|size| "\\begin{equation} \\end{x} \\begin{align}".repeat(size))?;
    assert_scales(|size| format!("{}\n", "+---".repeat(size)) + &"|  a\n".repeat(size))
}

#[test]
fn list_items_with_blocks_scale_with_input_size() -> Result<()> {
    assert_scales(|size| "- a\n  #+begin_example\n x\n  #+end_example\n".repeat(size))?;
    assert_scales(|size| "+---+\n| a |\n".repeat(size) + "+---+\n")
}

#[test]
fn list_items_with_keywords_drawers_and_nested_lists_scale_with_input_size() -> Result<()> {
    assert_scales(|size| "- a\n  #+name: n\n  #+begin_quote\n  q\n  #+end_quote\n".repeat(size))?;
    assert_scales(|size| "- a\n  :PROPERTIES:\n  :key: value\n  :END:\n".repeat(size))?;
    assert_scales(|size| "- a\n  #+begin_src sh\n  echo\n  #+end_src\n".repeat(size))?;
    assert_scales(|size| "- a\n  #+begin_example\n".repeat(size))?;
    assert_scales(|size| "- a\n  | x | y |\n".repeat(size))?;
    assert_scales(|size| {
        let nested: String = (0..10).map(|level| "  ".repeat(level) + "- x\n").collect();
        nested.repeat(size)
    })
}

#[test]
fn drawers_footnotes_and_source_blocks_scale_with_input_size() -> Result<()> {
    assert_scales(|size| ":NOTES:\ntext\n:END:\n".repeat(size))?;
    assert_scales(|size| {
        (0..size)
            .map(|i| format!("x[fn:{i}]\n\n[fn:{i}] y\n\n\n"))
            .collect()
    })?;
    assert_scales(|size| "#+begin_src python\nx = 1\n#+end_src\n".repeat(size))?;
    assert_scales(|size| "#+begin_quote\n".repeat(size))
}

#[test]
fn deep_lists_cost_about_as_much_per_byte_as_flat_lists() -> Result<()> {
    // Line i of both inputs has 2 * i spaces. In the deep list they indent the
    // items, so the reader goes down to its nesting limit and stops there.
    let deep: String = (0..400).map(|i| "  ".repeat(i) + "- x\n").collect();
    let flat: String = (0..400)
        .map(|i| "- x".to_owned() + &"  ".repeat(i) + "\n")
        .collect();
    let error = read(&deep, &mut Context::pure()).err();
    assert!(
        error.is_some_and(|error| error.to_string().contains("nested too deeply")),
        "the deep list did not reach the nesting limit"
    );
    assert!(!read(&flat, &mut Context::pure())?.blocks.is_empty());
    if std::env::var_os("WEAVON_TIMING").is_some() {
        let _guard = TIMING_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let mut deep_time = Duration::MAX;
        let mut flat_time = Duration::MAX;
        for _ in 0..5 {
            deep_time = deep_time.min(cpu_time(&deep)?);
            flat_time = flat_time.min(cpu_time(&flat)?);
        }
        // The instruction ratio is 2.7, and it was 15 with the keyword check
        // of #91 on each line of a list item.
        assert!(
            deep_time < flat_time * 6,
            "{deep_time:?} versus {flat_time:?}"
        );
    }
    Ok(())
}

#[test]
fn citation_words_without_a_colon_scale_with_input_size() -> Result<()> {
    // The large input is "cite ".repeat(200_000).
    assert_scales(|size| "cite ".repeat(size * 50))
}
