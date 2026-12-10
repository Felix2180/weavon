use weavon_ast::{Block, Inline, Pandoc, Text};
use weavon_core::{CompatMode, Context};

use super::TEST_LIMITS;
use crate::{
    FilterEnvironment, LuaFilter, Mode, RuntimeLimits, apply_filter, enable_thread_pool,
    pool_stats, reset_pool_stats,
};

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

#[test]
fn vm_pool_reuses_states_and_respects_cache_key() {
    let _guard = enable_thread_pool();
    reset_pool_stats();

    let filter_a = LuaFilter {
        path: "upper.lua",
        source: b"local n = 0
function Str(el)
  n = n + 1
  return pandoc.Str(el.text:upper() .. ':' .. n)
end",
    };
    let filter_b = LuaFilter {
        path: "upper.lua",
        source: b"function Str(el) return pandoc.Str('B:' .. el.text) end",
    };

    let mut env = FilterEnvironment::new("html");
    env.limits = TEST_LIMITS;
    let mut ctx = Context::pure();

    let mut d1 = doc_with_text("one");
    apply_filter(&mut d1, &filter_a, &env, &mut ctx).unwrap();
    assert_eq!(first_str(&d1), "ONE:1");
    let s1 = pool_stats();
    assert_eq!(s1.misses, 1);
    assert_eq!(s1.hits, 0);
    assert_eq!(s1.cached, 1);

    // Second doc with same key reuses the cached VM AND starts local `n` fresh at 0.
    let mut d2 = doc_with_text("two");
    apply_filter(&mut d2, &filter_a, &env, &mut ctx).unwrap();
    assert_eq!(first_str(&d2), "TWO:1");
    let s2 = pool_stats();
    assert_eq!(s2.misses, 1);
    assert_eq!(s2.hits, 1);
    assert_eq!(s2.cached, 1);

    // Different content hash -> miss.
    let mut d3 = doc_with_text("three");
    apply_filter(&mut d3, &filter_b, &env, &mut ctx).unwrap();
    assert_eq!(first_str(&d3), "B:three");
    assert_eq!(pool_stats().misses, 2);

    // A restricted mode never uses the pool.
    let mut env_restricted = env.clone();
    env_restricted.mode = Mode::Restricted;
    let mut d4 = doc_with_text("four");
    apply_filter(&mut d4, &filter_a, &env_restricted, &mut ctx).unwrap();
    assert_eq!(first_str(&d4), "FOUR:1");
    assert_eq!(pool_stats().misses, 2);

    // Different compat_mode -> miss.
    let mut ctx_native = Context::pure();
    ctx_native.set_compat_mode(CompatMode::Native);
    let mut d5 = doc_with_text("five");
    apply_filter(&mut d5, &filter_a, &env, &mut ctx_native).unwrap();
    assert_eq!(first_str(&d5), "FIVE:1");
    assert_eq!(pool_stats().misses, 3);

    // Different limits -> miss.
    let mut env_lim = env.clone();
    env_lim.limits = RuntimeLimits {
        max_instructions: Some(1_000_000),
        max_memory: TEST_LIMITS.max_memory,
    };
    let mut d6 = doc_with_text("six");
    apply_filter(&mut d6, &filter_a, &env_lim, &mut ctx).unwrap();
    assert_eq!(first_str(&d6), "SIX:1");
    assert_eq!(pool_stats().misses, 4);

    drop(_guard);
    assert_eq!(pool_stats().cached, 0);
}

#[test]
fn vm_pool_isolates_globals_metatables_registry_modules_and_open_files() {
    let _guard = enable_thread_pool();
    reset_pool_stats();

    let dir =
        std::env::temp_dir().join(format!("weavon-lua-pool-isolation-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let file_path = dir.join("doc1_open.txt");
    let file_path_str = file_path.to_string_lossy().replace('\\', "/");

    let script = format!(
        r#"
function Pandoc(doc)
  local tag = pandoc.utils.stringify(doc)
  if tag == 'doc1' then
    -- 1. Global mutation and deletion
    LEAKED_GLOBAL = 'from-doc1'
    _G.extra_table = {{ secret = 1 }}
    -- 2. Metatable mutation on shared types (string, pandoc.List, Str)
    getmetatable('').leaked_str_mt = 'from-doc1'
    pandoc.List.leaked_list_method = 'from-doc1'
    debug.getmetatable(pandoc.Str('x')).leaked_ast_mt = 'from-doc1'
    -- 3. Registry value
    debug.getregistry().leaked_reg = 'from-doc1'
    -- 4. Loaded module
    package.loaded['leaked.mod'] = {{ origin = 'doc1' }}
    -- 5. Open file left unclosed + redirected default io.output
    local f = assert(io.open({file_path_str:?}, 'w'))
    f:write('written-by-doc1')
    io.output(f)
    -- 6. Mutate PANDOC_WRITER_OPTIONS and verify doc1's PANDOC_READER_OPTIONS
    assert(PANDOC_READER_OPTIONS.columns == 55, 'doc1 reader columns: ' .. tostring(PANDOC_READER_OPTIONS.columns))
    PANDOC_WRITER_OPTIONS.columns = 22
    return pandoc.Pandoc({{pandoc.Para({{pandoc.Str('doc1-ok|' .. FORMAT .. '|' .. PANDOC_STATE.input_files[1])}})}})
  else
    assert(LEAKED_GLOBAL == nil, 'global leaked: ' .. tostring(LEAKED_GLOBAL))
    assert(_G.extra_table == nil, 'extra_table leaked')
    assert(getmetatable('').leaked_str_mt == nil, 'string metatable leaked')
    assert(pandoc.List.leaked_list_method == nil, 'pandoc.List metatable leaked')
    assert(debug.getmetatable(pandoc.Str('x')).leaked_ast_mt == nil, 'AST metatable leaked')
    assert(debug.getregistry().leaked_reg == nil, 'registry leaked')
    assert(package.loaded['leaked.mod'] == nil, 'package.loaded leaked')
    assert(io.output() == io.stdout, 'io.output redirected file leaked')
    assert(PANDOC_READER_OPTIONS.columns == 99, 'reader options leaked: ' .. tostring(PANDOC_READER_OPTIONS.columns))
    assert(PANDOC_WRITER_OPTIONS.columns == 80, 'writer options leaked: ' .. tostring(PANDOC_WRITER_OPTIONS.columns))
    return pandoc.Pandoc({{pandoc.Para({{pandoc.Str('doc2-clean|' .. FORMAT .. '|' .. PANDOC_STATE.input_files[1])}})}})
  end
end
"#
    );

    let filter = LuaFilter {
        path: "isolate.lua",
        source: script.as_bytes(),
    };

    let mut env1 = FilterEnvironment::new("html");
    env1.limits = TEST_LIMITS;
    env1.reader_options.columns = 55;
    env1.input_files = vec![Text::from("first.md")];

    let mut env2 = FilterEnvironment::new("latex");
    env2.limits = TEST_LIMITS;
    env2.reader_options.columns = 99;
    env2.writer_options.columns = 80;
    env2.input_files = vec![Text::from("second.md")];

    let mut ctx = Context::pure();
    let mut d1 = doc_with_text("doc1");
    apply_filter(&mut d1, &filter, &env1, &mut ctx).unwrap();
    assert_eq!(first_str(&d1), "doc1-ok|html|first.md");

    // The unclosed file handle from doc1 was closed and flushed before doc2 ran.
    let written = std::fs::read_to_string(&file_path).unwrap_or_default();
    assert_eq!(written, "written-by-doc1");

    let mut d2 = doc_with_text("doc2");
    apply_filter(&mut d2, &filter, &env2, &mut ctx).unwrap();
    assert_eq!(first_str(&d2), "doc2-clean|latex|second.md");

    // Pool reused the same VM (hits == 1) after full reset!
    assert_eq!(pool_stats().hits, 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn vm_pool_resets_instruction_budget_and_evicts_stopped_or_tainted_states() {
    let _guard = enable_thread_pool();
    reset_pool_stats();

    // Budget big enough for one doc (~40k instructions) but NOT two cumulative docs if un-reset.
    let filter = LuaFilter {
        path: "loop.lua",
        source: b"function Str(el)
  local s = 0
  if el.text == 'boom' then
    while true do s = s + 1 end
  end
  for i = 1, 8000 do s = s + i end
  return pandoc.Str(el.text .. ':' .. s)
end",
    };

    let mut env = FilterEnvironment::new("html");
    env.limits = RuntimeLimits {
        max_instructions: Some(120_000),
        max_memory: Some(16 << 20),
    };
    let mut ctx = Context::pure();

    // Run 4 docs in a row; if instruction counter were not reset, doc 3 or 4 would fail.
    for idx in 0..4 {
        let mut d = doc_with_text(&format!("ok{idx}"));
        apply_filter(&mut d, &filter, &env, &mut ctx).unwrap();
        assert_eq!(first_str(&d), format!("ok{idx}:32004000"));
    }
    assert_eq!(pool_stats().hits, 3);
    assert_eq!(pool_stats().evictions, 0);

    // Hit the instruction limit -> must fail AND evict the stopped state.
    let mut bad = doc_with_text("boom");
    let err = apply_filter(&mut bad, &filter, &env, &mut ctx).unwrap_err();
    assert!(
        err.to_string().contains("instruction limit"),
        "unexpected error: {err}"
    );
    assert_eq!(pool_stats().evictions, 1);
    assert_eq!(pool_stats().cached, 0);

    // Next doc gets a fresh healthy state and succeeds.
    let mut after = doc_with_text("recovered");
    apply_filter(&mut after, &filter, &env, &mut ctx).unwrap();
    assert_eq!(first_str(&after), "recovered:32004000");

    // A filter that installs a custom debug hook taints and evicts its state.
    let hook_filter = LuaFilter {
        path: "hook.lua",
        source: b"function Str(el)
  if el.text == 'hook' then
    debug.sethook(function() end, 'c')
  end
  return pandoc.Str('H:' .. el.text)
end",
    };
    let mut h1 = doc_with_text("hook");
    apply_filter(&mut h1, &hook_filter, &env, &mut ctx).unwrap();
    assert_eq!(first_str(&h1), "H:hook");
    assert_eq!(pool_stats().evictions, 2);

    let mut h2 = doc_with_text("clean");
    apply_filter(&mut h2, &hook_filter, &env, &mut ctx).unwrap();
    assert_eq!(first_str(&h2), "H:clean");
}

#[test]
fn vm_pool_runs_independently_across_parallel_worker_threads() {
    let filter_src = b"function Str(el) return pandoc.Str(el.text:upper()) end";
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for worker_id in 0..4usize {
            handles.push(scope.spawn(move || {
                let _guard = enable_thread_pool();
                reset_pool_stats();
                let filter = LuaFilter {
                    path: "parallel.lua",
                    source: filter_src,
                };
                let mut env = FilterEnvironment::new("html");
                env.limits = TEST_LIMITS;
                let mut ctx = Context::pure();
                for doc_id in 0..10usize {
                    let mut doc = doc_with_text(&format!("w{worker_id}_d{doc_id}"));
                    apply_filter(&mut doc, &filter, &env, &mut ctx).unwrap();
                    assert_eq!(first_str(&doc), format!("W{worker_id}_D{doc_id}"));
                }
                let stats = pool_stats();
                assert_eq!(stats.misses, 1);
                assert_eq!(stats.hits, 9);
                assert_eq!(stats.evictions, 0);
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
    });
}
