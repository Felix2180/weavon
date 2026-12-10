//! Tests of the memory of LPeg patterns. A script that keeps or brings back a
//! pattern, or that changes the code of a pattern, gets the match result or a
//! Lua error, never a read of freed memory. Run these tests with the C address
//! sanitizer to see a read of freed memory that gives no wrong result.

use super::{eval, state};
use crate::Mode;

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
