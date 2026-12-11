//! Tests of the memory of LPeg patterns. A script that keeps or brings back a
//! pattern, or that changes the code of a pattern, gets the match result or a
//! Lua error, never a read of freed memory. Run these tests with the C address
//! sanitizer to see a read of freed memory that gives no wrong result.

use super::{error_text, eval, run, state};
use crate::{INSTRUCTION_LIMIT_MESSAGE, LuaRuntime, Mode, RuntimeLimits};

/// Restricted and sandboxed mode hide the metatable of a pattern, so a script
/// cannot give a pattern a finalizer.
#[test]
fn a_script_of_a_restricted_mode_cannot_reach_the_pattern_metatable() {
    for mode in [Mode::Restricted, Mode::Sandboxed] {
        assert_eq!(
            eval(&state(mode), "return tostring(getmetatable(lpeg.P'a'))"),
            "false",
            "{mode:?}"
        );
    }
}

/// In full mode a finalizer of the script can bring a pattern back after a
/// collection. The pattern then matches as before, also when the script
/// calls each function of the pattern metatable on it during its match.
#[test]
fn a_pattern_that_a_finalizer_brings_back_keeps_its_code() {
    let result = eval(
        &state(Mode::Full),
        r#"
        local mt = getmetatable(lpeg.P'a')
        local functions = {}
        for key, value in pairs(mt) do
          if type(value) == 'function' then functions[key] = value end
        end
        local body = lpeg.P'x' * lpeg.C(lpeg.P'y'^1)
        local back
        local function each_function(p)
          for _, f in pairs(functions) do pcall(f, p) end
          local churn = {}
          for i = 1, 200 do churn[i] = string.rep('\255', 16 + i % 32) end
          collectgarbage()
        end
        mt.__gc = function(p) back = p end
        do
          local p = lpeg.Cmt(body, function(_, position, capture)
            if back then each_function(back) end
            return position, capture
          end)
          assert(p:match('xy') == 'y')
        end
        collectgarbage()
        collectgarbage()
        mt.__gc = functions.__gc
        assert(back, 'the finalizer did not run')
        return back:match('xyyy') .. ' ' .. back:match('xyy')
        "#,
    );
    assert_eq!(result, "yyy yy");
}

/// A pattern that only a table with weak keys holds is gone after a
/// collection, or it matches as before. During the match a collection runs,
/// and the script calls each finalizer that it reaches on the pattern.
#[test]
fn a_pattern_from_a_table_with_weak_keys_matches_or_is_gone() {
    for mode in [Mode::Full, Mode::Restricted, Mode::Sandboxed] {
        let result = eval(
            &state(mode),
            r#"
            local collecting, current = false, nil
            local function make()
              return lpeg.Cmt(lpeg.P'x', function(_, position)
                if collecting then
                  local mt = getmetatable(current)
                  local gc = type(mt) == 'table' and rawget(mt, '__gc')
                  if gc then pcall(gc, current) end
                  for i = 1, 50 do
                    collectgarbage('step', 0)
                    local churn = {}
                    for j = 1, 20 do churn[j] = string.rep('\255', 40 + j) end
                  end
                end
                return position
              end) * lpeg.C(lpeg.P'y'^1)
            end
            local rounds = 0
            for round = 1, 60 do
              local keys = setmetatable({}, {__mode = 'k'})
              local values = setmetatable({}, {__mode = 'v'})
              do
                local p = make()
                assert(p:match('xy') == 'y')
                keys[p] = true
                values[1] = p
              end
              for step = 1, 2000 do
                collectgarbage('step', 0)
                if values[1] == nil then break end
              end
              local q = next(keys)
              if values[1] == nil and q ~= nil then
                collecting, current = true, q
                assert(q:match('xyy') == 'yy')
                collecting, current = false, nil
              end
              rounds = round
            end
            return rounds
            "#,
        );
        assert_eq!(result, "60", "{mode:?}");
    }
}

/// In full mode a script can replace user value 2 of a pattern, where the
/// pattern keeps its code. A value that is not code gives a Lua error, and nil
/// makes the pattern compile its code again, also during its own match.
#[test]
fn a_pattern_with_a_replaced_code_value_gives_an_error_or_compiles_again() {
    let result = eval(
        &state(Mode::Full),
        r#"
        local p = lpeg.C(lpeg.P'a'^1)
        assert(p:match('aa') == 'aa')
        local results = {}
        for _, value in ipairs({io.stdout, lpeg.P'b', {}, 'text', 1, true}) do
          debug.setuservalue(p, value, 2)
          local ok, message = pcall(lpeg.match, p, 'aa')
          results[#results + 1] = tostring(ok)
          assert(not ok and message:find('the pattern has no valid code', 1, true), message)
        end
        debug.setuservalue(p, nil, 2)
        results[#results + 1] = p:match('aaa')
        local q
        q = lpeg.Cmt(lpeg.P'a', function(_, position)
          debug.setuservalue(q, nil, 2)
          collectgarbage()
          collectgarbage()
          return position
        end) * lpeg.C(lpeg.P'b'^1)
        results[#results + 1] = q:match('abb')
        results[#results + 1] = q:match('abbb')
        return table.concat(results, ' ')
        "#,
    );
    assert_eq!(result, "false false false false false false aaa bb bbb");
}

/// LPeg keeps the size of a pattern tree in a C `int`. A pattern whose size
/// is larger than that gives a Lua error before LPeg makes the tree, and the
/// state stays usable.
#[test]
fn a_pattern_too_large_for_lpeg_gives_a_lua_error() {
    for mode in [Mode::Restricted, Mode::Sandboxed] {
        let runtime = state(mode);
        for code in [
            "return lpeg.P'pq' ^ ((1 << 30) + 5)",
            "return lpeg.P'q' ^ -((1 << 30) + 3)",
            "return lpeg.P(-(1 << 31))",
            "local p = lpeg.P(string.rep('x', 3 << 19)) \
             local g = {'r1'} for i = 1, 700 do g['r' .. i] = p end \
             return lpeg.P(g)",
        ] {
            let text = eval(
                &runtime,
                &format!(
                    "local ok, e = pcall(function() {code} end) \
                     return tostring(ok) .. ' ' .. tostring(e)"
                ),
            );
            assert!(
                text.starts_with("false ") && text.contains("pattern too large"),
                "{mode:?} {code}: {text}"
            );
            assert_eq!(
                eval(&runtime, "return lpeg.match(lpeg.C(lpeg.P'q'^1), 'qq')"),
                "qq"
            );
        }
    }
}

/// Each recursive walk of a pattern tree stops before the C stack of its
/// thread ends, and a deeper tree gives the Lua error "pattern nesting too
/// deep". The test runs on a thread with a stack smaller than the stack of a
/// library caller, below many nested Lua calls. Each shape grows a pattern,
/// and walks it at sizes that double, until the walk gives an error. The
/// result gives the largest size that walked.
#[test]
fn a_pattern_nested_too_deep_gives_a_lua_error_on_a_small_stack() {
    const SCRIPT: &str = r#"
        local function nest(n, f)
          if n == 0 then return f() end
          local ok, result = pcall(nest, n - 1, f)
          assert(ok, result)
          return result
        end
        local function match(p) return lpeg.match(p, '') end
        lpeg.setmaxstack(10000)
        local shapes = {
          {'capture', function(p) return lpeg.C(p) end, match},
          {'choice', function(p) return lpeg.P'ab' + p end,
           function(p) return lpeg.match(p^0, '') end},
          {'grammar', function(p) return lpeg.P{p * 'g'} end, match},
          {'rule', function(p) return (p * 'a') + 'b' end,
           function(p) return lpeg.P{p} end},
          {'loop', function(p) return p * 'a' end, function(p) return p^1 end},
          {'behind', function(p) return p * #lpeg.P'a' end, lpeg.B},
          {'keys', function(p) return lpeg.Cc(true) * (p + 'x') end,
           function(p) return p end},
        }
        return nest(180, function()
          local results = {}
          for _, shape in ipairs(shapes) do
            local name, step, walk = shape[1], shape[2], shape[3]
            local p, walked, next_walk, message = lpeg.P'x', 0, 25, 'none'
            for size = 1, 20000 do
              local ok, q = pcall(step, p)
              if not ok then message = tostring(q) break end
              p = q
              if size == next_walk then
                local done, e = pcall(walk, p)
                if not done then message = tostring(e) break end
                walked, next_walk = size, next_walk * 2
              end
            end
            results[#results + 1] = name .. ' ' .. walked .. ' ' .. message
          end
          return table.concat(results, '\n')
        end)
        "#;
    // A run with the C address sanitizer has larger C frames, and it sets
    // RUST_MIN_STACK to a larger stack. The clamp keeps the stack small
    // enough that each walk stops before the sizes of the script end.
    let stack = std::env::var("RUST_MIN_STACK")
        .ok()
        .and_then(|value| value.parse().ok())
        .map_or(3 << 19, |size: usize| size.clamp(2 << 20, 4 << 20));
    for mode in [Mode::Restricted, Mode::Sandboxed] {
        let result = std::thread::Builder::new()
            .stack_size(stack)
            .spawn(move || eval(&state(mode), SCRIPT))
            .unwrap()
            .join()
            .unwrap();
        for line in result.lines() {
            let mut fields = line.splitn(3, ' ');
            let (name, walked, message) = (
                fields.next().unwrap(),
                fields.next().unwrap().parse::<u32>().unwrap(),
                fields.next().unwrap(),
            );
            let least = if name == "grammar" { 50 } else { 800 };
            assert!(
                walked >= least && message.ends_with("pattern nesting too deep"),
                "{mode:?} {line}"
            );
        }
    }
}

/// A pattern of nested captures that <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->
/// compiles on its main thread also compiles on a thread with the same stack.
/// `GHCRTS=-M3g $WEAVON_ORACLE_PANDOC lua FILE` gives `true nil` for each
/// depth here, on a main thread with a stack of the size of the thread of
/// the test.
#[test]
fn a_pattern_as_deep_as_pandoc_compiles_also_compiles() {
    const SCRIPT: &str = r#"
        local results = {}
        for _, depth in ipairs({3000, 3999, 20000}) do
          local p = lpeg.P'a'
          for _ = 1, depth do p = lpeg.C(p) end
          local ok, value = pcall(lpeg.match, p, 'b')
          results[#results + 1] = depth .. ' ' .. tostring(ok) .. ' ' .. tostring(value)
        end
        return table.concat(results, '\n')
        "#;
    let stack = std::env::var("RUST_MIN_STACK")
        .ok()
        .and_then(|value| value.parse().ok())
        .map_or(8 << 20, |size: usize| size.max(8 << 20));
    for mode in [Mode::Restricted, Mode::Sandboxed] {
        let result = std::thread::Builder::new()
            .stack_size(stack)
            .spawn(move || eval(&state(mode), SCRIPT))
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(
            result, "3000 true nil\n3999 true nil\n20000 true nil",
            "{mode:?}"
        );
    }
}

/// A walk keeps only a small part of the stack for the frames after it, so
/// a library caller on a thread of the default size compiles a pattern of
/// 7500 nested captures. Pandoc also compiles it.
#[test]
fn a_pattern_of_many_nested_captures_compiles_on_the_stack_of_a_library_caller() {
    const SCRIPT: &str = r#"
        local p = lpeg.P'a'
        for _ = 1, 7500 do p = lpeg.C(p) end
        return tostring(lpeg.match(p, 'b'))
        "#;
    let stack = std::env::var("RUST_MIN_STACK")
        .ok()
        .and_then(|value| value.parse().ok())
        .map_or(2 << 20, |size: usize| size.clamp(2 << 20, 8 << 20));
    for mode in [Mode::Restricted, Mode::Sandboxed] {
        let result = std::thread::Builder::new()
            .stack_size(stack)
            .spawn(move || eval(&state(mode), SCRIPT))
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(result, "nil", "{mode:?}");
    }
}

#[cfg(unix)]
#[test]
#[ignore = "runs only as the child of the test below"]
fn child_handles_the_error_of_a_deep_pattern_with_nested_calls() {
    const SCRIPT: &str = r#"
        local function nested(n)
          if n == 0 then return 'handled' end
          return (string.gsub('a', 'a', function() return nested(n - 1) end))
        end
        local p, size = lpeg.P'a', 0
        for _, stop in ipairs({1000, 2000, 4000, 8000, 16000, 32000, 64000, 128000}) do
          while size < stop do p, size = lpeg.C(p), size + 1 end
          local ok, message = xpcall(lpeg.match,
            function(m) return nested(190) .. ' ' .. m end, p, 'b')
          if not ok then return message end
        end
        return 'no error'
        "#;
    if !super::host::in_child() {
        return;
    }
    let result = std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(|| eval(&state(Mode::Sandboxed), SCRIPT))
        .unwrap()
        .join()
        .unwrap();
    println!("{result}");
}

/// The message handler of an error of a pattern walk runs with the stack
/// that its caller has, as for each other error. A handler that nests 190
/// C calls of Lua then has the stack that it needs.
#[cfg(unix)]
#[test]
fn the_error_of_a_deep_pattern_leaves_the_stack_to_the_message_handler() {
    let output = super::host::run_child_test(
        "tests::lpeg::child_handles_the_error_of_a_deep_pattern_with_nested_calls",
        &[],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("handled pattern nesting too deep\n"),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
#[ignore = "runs only as the child of the test below"]
fn child_collects_garbage_during_a_deep_pattern_walk() {
    const SCRIPT: &str = r#"
        local depth, nested = 0
        nested = lpeg.Cmt(lpeg.P(true), function()
          if depth < 100 then
            depth = depth + 1
            lpeg.match(nested, '')
            depth = depth - 1
          end
          return true
        end)
        lpeg.match(nested, '')
        local mt, runs, arm = {}, 0, 0
        mt.__gc = function()
          if arm > 0 then arm = arm - 1 setmetatable({}, mt) end
          lpeg.match(nested, '')
          runs = runs + 1
        end
        local p, size, good = lpeg.P'a', 0, nil
        for _, stop in ipairs({1000, 2000, 4000, 8000, 16000, 32000, 64000, 128000}) do
          while size < stop do p, size = lpeg.C(p), size + 1 end
          if not pcall(lpeg.match, p, 'b') then break end
          good = {p, size}
        end
        p, size, good = good[1], good[2], nil
        repeat
          for _ = 1, 500 do p, size = lpeg.C(p), size + 1 end
        until not pcall(lpeg.match, p, 'b')
        local last = 2 * (size - 1000)
        while size < last do p, size = lpeg.C(p), size + 1 end
        collectgarbage()
        collectgarbage('generational', 1, 100)
        collectgarbage('stop')
        arm = 20
        for _ = 1, 20 do setmetatable({}, mt) end
        collectgarbage('restart')
        local ok, message = pcall(lpeg.match, p, 'b')
        collectgarbage()
        return message .. ' ' .. tostring(runs > 0)
        "#;
    if !super::host::in_child() {
        return;
    }
    let result = std::thread::Builder::new()
        .stack_size(4 << 20)
        .spawn(|| eval(&state(Mode::Full), SCRIPT))
        .unwrap()
        .join()
        .unwrap();
    println!("{result}");
}

/// A finalizer does not run on the C stack of a pattern walk. The code
/// block of a pattern grows at about half the depth of its walk, and the
/// script makes that depth come near the end of the stack. A finalizer that
/// nests 100 calls of `lpeg.match` then has the stack that it needs.
#[cfg(unix)]
#[test]
fn a_finalizer_does_not_run_on_the_stack_of_a_pattern_walk() {
    let output = super::host::run_child_test(
        "tests::lpeg::child_collects_garbage_during_a_deep_pattern_walk",
        &[],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("pattern nesting too deep true\n"),
        "{stdout}"
    );
}

/// A walk of a pattern tree counts against the instruction limit. In a
/// grammar where each rule calls the next rule two times, a walk visits the
/// last rule once for each path, so the number of visits doubles with each
/// rule. The instruction limit stops each of these walks.
#[test]
fn a_walk_of_a_pattern_tree_counts_against_the_instruction_limit() {
    let limits = RuntimeLimits {
        max_instructions: Some(20_000_000),
        max_memory: Some(64 << 20),
    };
    let grammar = |last: &str| {
        format!(
            "local g = {{'x1'}} \
             for i = 1, 48 do \
               g['x' .. i] = lpeg.V('x' .. (i + 1)) * lpeg.V('x' .. (i + 1)) \
             end \
             g.x49 = {last}"
        )
    };
    for mode in [Mode::Restricted, Mode::Sandboxed] {
        for code in [
            format!("{} return lpeg.P(g)", grammar("lpeg.P(true)")),
            format!("{} return lpeg.B(lpeg.P(g))", grammar("lpeg.P'y'")),
        ] {
            let runtime = LuaRuntime::with_limits(mode, limits).unwrap();
            let text = error_text(run(&runtime, &code));
            assert!(
                text.contains(INSTRUCTION_LIMIT_MESSAGE),
                "{mode:?} {code}: {text}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
#[ignore = "runs only as the child of the test below"]
fn child_matches_nested_captures_in_new_coroutines() {
    const SCRIPT: &str = r#"
        local p = lpeg.P'a'
        for _ = 1, 150 do p = lpeg.C(p) end
        local results = {}
        for _ = 1, 20 do
          local values = table.pack(coroutine.wrap(lpeg.match)(p, 'a'))
          results[#results + 1] = values.n .. ' '
            .. tostring(table.concat(values, '', 1, values.n) == string.rep('a', 150))
          collectgarbage()
        end
        return table.concat(results, ' ', 1, 2)
        "#;
    if !super::host::in_child() {
        return;
    }
    for mode in [Mode::Restricted, Mode::Sandboxed] {
        println!("{mode:?} {}", eval(&state(mode), SCRIPT));
    }
}

/// A match gives the values of nested captures after the captures that it
/// pushes first, so it checks the Lua stack before each value. A new
/// coroutine has a small Lua stack, and each match there gives all values.
#[cfg(unix)]
#[test]
fn a_match_of_nested_captures_gives_each_value_in_a_new_coroutine() {
    let output = super::host::run_child_test(
        "tests::lpeg::child_matches_nested_captures_in_new_coroutines",
        &[],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    for mode in ["Restricted", "Sandboxed"] {
        assert!(
            stdout.contains(&format!("{mode} 150 true 150 true\n")),
            "{stdout}"
        );
    }
}
