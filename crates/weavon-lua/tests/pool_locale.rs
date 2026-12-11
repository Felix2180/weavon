//! A Lua filter that changes the locale of the process does not change the
//! locale of the next document. The locale belongs to the process, so these
//! tests have their own process, and a lock runs them one at a time.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::unwrap_used,
    reason = "a failed step stops the test with a panic"
)]

use std::sync::Mutex;

use weavon_ast::{Block, Inline, Pandoc, Text};
use weavon_core::Context;
use weavon_lua::{
    FilterEnvironment, LuaFilter, LuaRuntime, Mode, apply_filter, enable_thread_pool, pool_stats,
    reset_pool_stats,
};

static LOCALE: Mutex<()> = Mutex::new(());

fn doc_with_text(text: &str) -> Pandoc {
    Pandoc {
        blocks: vec![Block::Para(vec![Inline::Str(Text::from(text))])],
        ..Pandoc::default()
    }
}

fn first_str(doc: &Pandoc) -> String {
    match doc.blocks.first() {
        Some(Block::Para(inlines)) => match inlines.first() {
            Some(Inline::Str(s)) => s.to_string(),
            other => format!("{other:?}"),
        },
        other => format!("{other:?}"),
    }
}

/// A document changes the character locale of the process and then fails.
/// The next document of the filter starts in the locale from before the
/// change, with the pool and without it. Each run of
/// `GHCRTS=-M3g $WEAVON_ORACLE_PANDOC FILE -t plain --lua-filter` starts in
/// the locale of the environment, so for 2 files Pandoc gives the same.
#[test]
fn a_document_after_a_failed_change_of_the_locale_sees_the_first_locale() {
    let _lock = LOCALE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let filter = LuaFilter {
        path: "locale.lua",
        source: br"
        function Pandoc(doc)
          if pandoc.utils.stringify(doc) == 'write' then
            local start = os.setlocale(nil, 'ctype')
            local other = start == 'C'
              and (os.setlocale('C.UTF-8', 'ctype') or os.setlocale('en_US.UTF-8', 'ctype'))
              or os.setlocale('C', 'ctype')
            error('changed ' .. tostring(other ~= nil and other ~= start))
          end
          return pandoc.Pandoc({ pandoc.Para({ pandoc.Str(os.setlocale(nil, 'ctype')) }) })
        end",
    };
    for pooled in [true, false] {
        let _guard = pooled.then(enable_thread_pool);
        let env = FilterEnvironment::new("html");
        let mut ctx = Context::pure();
        let mut before = doc_with_text("read");
        apply_filter(&mut before, &filter, &env, &mut ctx).unwrap();
        let mut failing = doc_with_text("write");
        let error = apply_filter(&mut failing, &filter, &env, &mut ctx).unwrap_err();
        assert!(error.to_string().contains("changed true"), "{error}");
        let mut after = doc_with_text("read");
        apply_filter(&mut after, &filter, &env, &mut ctx).unwrap();
        assert_eq!(first_str(&after), first_str(&before), "pooled {pooled}");
    }
}

/// A document changes the number locale of the process, in its run or in a
/// finalizer that runs after the run. The next document of the filter
/// starts in the locale of each category from before the change, with the
/// pool and without it. Each run of Pandoc starts in the locale of the
/// environment. The new locale has the decimal point of the C locale.
#[test]
fn a_document_after_a_change_of_the_number_locale_sees_the_first_locale() {
    let _lock = LOCALE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let filter = LuaFilter {
        path: "locale.lua",
        source: br"
        local function change()
          assert(os.setlocale('C.UTF-8', 'numeric') or os.setlocale('en_US.UTF-8', 'numeric'))
        end
        function Pandoc(doc)
          local text = pandoc.utils.stringify(doc)
          local start = os.setlocale(nil, 'all')
          if text == 'run' then
            change()
            assert(os.setlocale(nil, 'all') ~= start, 'no change')
          elseif text == 'finalizer' then
            setmetatable({}, { __gc = change })
          end
          return pandoc.Pandoc({ pandoc.Para({ pandoc.Str(start) }) })
        end",
    };
    for change in ["run", "finalizer"] {
        for pooled in [true, false] {
            let _guard = pooled.then(enable_thread_pool);
            let env = FilterEnvironment::new("html");
            let mut ctx = Context::pure();
            let mut before = doc_with_text("read");
            apply_filter(&mut before, &filter, &env, &mut ctx).unwrap();
            let mut changing = doc_with_text(change);
            apply_filter(&mut changing, &filter, &env, &mut ctx).unwrap();
            let mut after = doc_with_text("read");
            apply_filter(&mut after, &filter, &env, &mut ctx).unwrap();
            assert_eq!(
                first_str(&after),
                first_str(&before),
                "{change} pooled {pooled}"
            );
        }
    }
}

/// With a locale whose categories differ, threads that each reuse their
/// pooled state read the locale at the same time. Each read gives the whole
/// name, so the pool keeps each state.
#[test]
fn pooled_states_on_parallel_threads_keep_the_locale() {
    let _lock = LOCALE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let probe = LuaRuntime::new(Mode::Full).unwrap();
    probe
        .run(
            "probe",
            br"assert(os.setlocale('C.UTF-8', 'ctype') or os.setlocale('en_US.UTF-8', 'ctype'))",
        )
        .unwrap();
    drop(probe);
    let filter = LuaFilter {
        path: "parallel.lua",
        source: b"function Str(el) return pandoc.Str(el.text:upper()) end",
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    let _guard = enable_thread_pool();
                    reset_pool_stats();
                    let env = FilterEnvironment::new("html");
                    let mut ctx = Context::pure();
                    for _ in 0..400 {
                        apply_filter(&mut doc_with_text("a"), &filter, &env, &mut ctx).unwrap();
                    }
                    pool_stats().misses
                })
            })
            .collect();
        for worker in workers {
            assert_eq!(worker.join().unwrap(), 1);
        }
    });
}
