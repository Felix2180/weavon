//! Tests of the `debug` library of full mode. A script keeps each use that
//! changes only its own values. A change to a value of the host gives a Lua
//! error, and the hook of the host stays when a script sets a hook.

use std::time::{Duration, Instant};

use weavon_ast::{Block, Inline, Pandoc};
use weavon_core::{Context, Error};

use super::{environment, eval, state, unlimited};
use crate::{INSTRUCTION_LIMIT_MESSAGE, LuaFilter, Mode, apply_filter};

fn filter_output(source: &str) -> String {
    let mut doc = Pandoc {
        blocks: vec![Block::Para(vec![Inline::Str("a".into())])],
        ..Pandoc::default()
    };
    let filter = LuaFilter {
        path: "debug.lua",
        source: source.as_bytes(),
    };
    apply_filter(&mut doc, &filter, &environment(), &mut Context::pure()).unwrap();
    match doc.blocks.first() {
        Some(Block::Para(inlines)) => match inlines.first() {
            Some(Inline::Str(text)) => text.to_string(),
            other => format!("{other:?}"),
        },
        other => format!("{other:?}"),
    }
}

fn filter_value(code: &str) -> String {
    filter_output(&format!(
        "local result = (function()\n{code}\nend)()\n\
         function Pandoc() return pandoc.Pandoc({{pandoc.Para({{pandoc.Str(result)}})}}) end"
    ))
}

fn run_until_the_deadline(source: &str) -> Error {
    let filter_source = format!("function Pandoc(doc)\n{source}\nend");
    let filter = LuaFilter {
        path: "endless-hook.lua",
        source: filter_source.as_bytes(),
    };
    let mut context = Context::pure();
    context.set_deadline(Some(Instant::now() + Duration::from_millis(100)));
    let start = Instant::now();
    let error = apply_filter(
        &mut Pandoc::default(),
        &filter,
        &unlimited(Mode::Full),
        &mut context,
    )
    .unwrap_err();
    if std::env::var_os("WEAVON_TIMING").is_some() {
        assert!(start.elapsed() < Duration::from_secs(10), "{source}");
    }
    error
}

#[test]
fn the_debug_library_refuses_each_change_to_a_value_of_the_host() {
    let refusals = filter_value(
        r#"
        local str = pandoc.Str 'a'
        local cases = {
          { 'getupvalue', function() return debug.getupvalue(math.random, 1) end },
          { 'setupvalue', function() return debug.setupvalue(math.random, 1, 0) end },
          { 'upvalueid', function() return debug.upvalueid(math.random, 1) end },
          { 'setmetatable', function() return debug.setmetatable(str, nil) end },
          { 'setmetatable of a file', function() return debug.setmetatable(io.stdout, {}) end },
          { 'setlocal', function()
              table.sort({ 3, 2, 1 }, function() debug.setlocal(2, 1, 0) return false end)
            end },
        }
        local lines = {}
        for _, case in ipairs(cases) do
          local ok, message = pcall(case[2])
          lines[#lines + 1] = case[1] .. ': '
            .. (ok and 'permitted' or tostring(message):match('%((.*)%)$') or tostring(message))
        end
        return table.concat(lines, '\n')
        "#,
    );
    assert_eq!(
        refusals,
        "getupvalue: Lua function expected\n\
         setupvalue: Lua function expected\n\
         upvalueid: Lua function expected\n\
         setmetatable: a userdata keeps its metatable\n\
         setmetatable of a file: a userdata keeps its metatable\n\
         setlocal: level is a C function"
    );
    let protected = filter_value(
        "local r = debug.getregistry() r.mine = 1 \
         return tostring(debug.getmetatable(pandoc.Str 'a')) .. ' ' .. type(r) .. ' ' \
         .. tostring(debug.getregistry().mine) .. ' ' .. tostring(r[1]) .. ' ' .. tostring(r[2])",
    );
    assert_eq!(protected, "false table 1 nil nil");
}

/// Each function of the `debug` library gives the result of Pandoc 3.14 on
/// values of the host. The expected text is the output of
/// `GHCRTS=-M3g $WEAVON_ORACLE_PANDOC lua` on the same script.
#[test]
fn the_debug_library_gives_the_results_of_pandoc_on_values_of_the_host() {
    let results = filter_value(
        r#"
        local lines = {}
        local function show(value)
          local kind = type(value)
          if kind == 'table' or kind == 'function' or kind == 'userdata' or kind == 'thread' then
            return kind
          end
          return tostring(value)
        end
        local function add(label, ...)
          local t = table.pack(...)
          for i = 1, t.n do t[i] = show(t[i]) end
          lines[#lines + 1] = label .. ': ' .. table.concat(t, ' ', 1, t.n)
        end
        add('getupvalue of a C function', pcall(debug.getupvalue, math.random, 1))
        add('getupvalue past the last', pcall(debug.getupvalue, math.random, 2))
        add('upvalueid of a C function', pcall(debug.upvalueid, math.random, 1))
        add('upvalueid past the last', pcall(debug.upvalueid, math.random, 2))
        add('setupvalue past the last', pcall(debug.setupvalue, math.random, 2, 0))
        local registry = debug.getregistry()
        add('registry', registry[2] == _G, registry._LOADED.string == string)
        add('getmetatable of a file', debug.getmetatable(io.stdout) == getmetatable(io.stdout))
        local file = io.tmpfile()
        local mt = debug.getmetatable(file)
        add('setmetatable of a file', debug.setmetatable(file, nil) == file, getmetatable(file))
        debug.setmetatable(file, mt)
        file:close()
        add('setuservalue of a file', debug.setuservalue(io.stdout, {}, 1))
        add('getuservalue of a file', debug.getuservalue(io.stdout, 1))
        table.sort({ 2, 1 }, function(a, b)
          local name, value = debug.getlocal(2, 1)
          add('setlocal of a C level', name, debug.setlocal(2, 1, value))
          return a < b
        end)
        return table.concat(lines, '\n')
        "#,
    );
    assert_eq!(
        results,
        "getupvalue of a C function: true  userdata\n\
         getupvalue past the last: true\n\
         upvalueid of a C function: true userdata\n\
         upvalueid past the last: true nil\n\
         setupvalue past the last: true\n\
         registry: true true\n\
         getmetatable of a file: true\n\
         setmetatable of a file: true nil\n\
         setuservalue of a file: nil\n\
         getuservalue of a file: nil\n\
         setlocal of a C level: (C temporary) (C temporary)"
    );
}

/// A change to an upvalue of a C function gives a Lua error, and the function
/// works after it. Pandoc 3.14 ends with a segmentation fault (exit 139) on
/// the same call, so this is the one place where full mode differs.
#[test]
fn a_change_to_an_upvalue_of_a_c_function_gives_an_error() {
    let result = filter_value(
        "local ok, message = pcall(debug.setupvalue, math.random, 1, 0) \
         return tostring(ok) .. ' ' .. tostring(message):match('%((.*)%)$') \
         .. ' ' .. math.type(math.random(3))",
    );
    assert_eq!(result, "false Lua function expected integer");
}

#[test]
fn a_script_keeps_each_use_of_the_debug_library_on_its_own_values() {
    let uses = filter_value(
        r#"
        local lines = {}
        local function add(...)
          local t = table.pack(...)
          for i = 1, t.n do t[i] = tostring(t[i]) end
          lines[#lines + 1] = table.concat(t, ' ')
        end
        local up = 1
        local function f() return up end
        local function g() return 0 end
        local other = 7
        local function h() return other end
        add('getupvalue', debug.getupvalue(f, 1))
        add('setupvalue', debug.setupvalue(f, 1, 2), f())
        add('upvalueid', debug.upvalueid(f, 1) == debug.upvalueid(f, 1))
        debug.upvaluejoin(h, 1, f, 1)
        add('upvaluejoin', h())
        add('getinfo', debug.getinfo(1, 'S').what, debug.getinfo(print).what)
        local function locals(a)
          local name, value = debug.getlocal(1, 1)
          debug.setlocal(1, 1, 'changed')
          return name, value, a
        end
        add('getlocal and setlocal', locals('given'))
        local t = debug.setmetatable({}, { __index = function() return 'from mt' end })
        add('setmetatable of a table', t.x, debug.getmetatable(t) ~= nil)
        debug.setmetatable(0, { __index = { double = function(n) return n * 2 end } })
        add('setmetatable of a number', (3):double())
        debug.setmetatable(0, nil)
        add('getmetatable of a string', debug.getmetatable('').__index == string)
        add('getuservalue', select('#', debug.getuservalue(pandoc.Str 'a')))
        add('traceback', debug.traceback('x'):match('^x\nstack traceback:') ~= nil)
        add('gethook', debug.gethook())
        return table.concat(lines, '\n')
        "#,
    );
    assert_eq!(
        uses,
        "getupvalue up 1\n\
         setupvalue up 2\n\
         upvalueid true\n\
         upvaluejoin 2\n\
         getinfo Lua C\n\
         getlocal and setlocal a given changed\n\
         setmetatable of a table from mt true\n\
         setmetatable of a number 6\n\
         getmetatable of a string true\n\
         getuservalue 2\n\
         traceback true\n\
         gethook nil"
    );
}

#[test]
fn an_object_keeps_its_metatable_when_a_script_changes_it_with_debug() {
    let output = filter_output(
        "function Str(s)\n\
           local ok, message = pcall(debug.setmetatable, s, nil)\n\
           assert(not ok, 'the metatable changed')\n\
           return pandoc.Str(pandoc.utils.type(s) .. ' ' .. s.text)\n\
         end",
    );
    assert_eq!(output, "Inline a");
}

#[test]
fn a_script_hook_gets_each_event_that_it_asks_for() {
    let runtime = state(Mode::Full);
    let events = eval(
        &runtime,
        r#"
        local events = { call = 0, ['return'] = 0, line = 0 }
        local function hook(event) events[event] = (events[event] or 0) + 1 end
        local function f() return 1 end
        debug.sethook(hook, 'crl')
        f()
        local got, mask, count = debug.gethook()
        debug.sethook()
        local after = debug.gethook()
        local counted = 0
        debug.sethook(function(event) if event == 'count' then counted = counted + 1 end end, '', 100)
        for i = 1, 100000 do end
        debug.sethook()
        local lines = 0
        local co = coroutine.create(function() local s = 0 for i = 1, 3 do s = s + i end return s end)
        debug.sethook(co, function(event) if event == 'line' then lines = lines + 1 end end, 'l')
        local main = debug.gethook()
        coroutine.resume(co)
        return table.concat({
          tostring(events.call > 0), tostring(events['return'] > 0), tostring(events.line > 0),
          tostring(got == hook), mask, count, tostring(after),
          tostring(counted >= 900 and counted <= 1100), tostring(lines > 0), tostring(main),
        }, ' ')
        "#,
    );
    assert_eq!(events, "true true true true crl 0 nil true true nil");
}

#[test]
fn a_script_hook_does_not_remove_the_deadline() {
    for source in [
        "debug.sethook() while true do end",
        "debug.sethook(function() end, 'l') while true do end",
        "debug.sethook(function() end, '', 1) while true do end",
        "debug.sethook(function() while true do end end, 'l') local x = 1",
        "debug.sethook(function() while true do end end, '', 1) while true do end",
        "debug.sethook(function() pcall(function() while true do end end) end, 'l') local x = 1",
        "while true do debug.sethook(function() end, 'r') end",
        "while true do debug.sethook(function() end, 'l') debug.sethook() end",
        "coroutine.wrap(function() debug.sethook(function() end, 'l') while true do end end)()",
        "local co = coroutine.create(function() while true do end end) \
         debug.sethook(co, function() end, 'c') coroutine.resume(co) while true do end",
    ] {
        let error = run_until_the_deadline(source);
        assert_eq!(error.to_string(), crate::DEADLINE_MESSAGE, "{source}");
    }
}

#[test]
fn a_script_hook_does_not_remove_the_step_limit() {
    for source in [
        "function Pandoc(doc) debug.sethook() while true do end end",
        "function Pandoc(doc) debug.sethook(function() end, 'l') while true do end end",
    ] {
        let filter = LuaFilter {
            path: "endless-hook.lua",
            source: source.as_bytes(),
        };
        let mut context = Context::pure();
        context.limits.max_filter_steps = 50_000;
        let error = apply_filter(
            &mut Pandoc::default(),
            &filter,
            &unlimited(Mode::Full),
            &mut context,
        )
        .unwrap_err();
        assert_eq!(error.exit_code(), 83, "{source}: {error}");
        assert!(
            error.to_string().contains(INSTRUCTION_LIMIT_MESSAGE),
            "{source}: {error}"
        );
    }
}

#[test]
fn no_value_that_a_script_can_reach_has_a_finalizer_of_the_host() {
    let output = filter_output(
        r#"
        local seen, found = {}, {}
        local function walk(v, depth)
          local kind = type(v)
          if seen[v] or depth > 8 or not (kind == 'table' or kind == 'function'
              or kind == 'userdata' or kind == 'thread') then return end
          seen[v] = true
          if kind == 'table' then
            for key, item in next, v do walk(key, depth + 1) walk(item, depth + 1) end
          elseif kind == 'function' then
            if debug.getinfo(v, 'S').what == 'C' then
              if pcall(debug.getupvalue, v, 1) then found[#found + 1] = 'C upvalue' end
            else
              for i = 1, 255 do
                local name, item = debug.getupvalue(v, i)
                if name == nil then break end
                walk(item, depth + 1)
              end
            end
          elseif kind == 'userdata' then
            local mt = debug.getmetatable(v)
            if type(mt) == 'table' and rawget(mt, '__gc') ~= nil
                and io.type(v) == nil and lpeg.type(v) == nil then
              found[#found + 1] = 'finalizer'
            end
            walk(debug.getuservalue(v), depth + 1)
          end
          walk(debug.getmetatable(v), depth + 1)
        end
        local function walk_stack()
          for level = 1, 100 do
            if not debug.getinfo(level) then break end
            for i = 1, 255 do
              local name, item = debug.getlocal(level, i)
              if name == nil then break end
              walk(item, 0)
            end
          end
        end
        function Str(s)
          walk_stack()
          table.sort({ 2, 1 }, function(a, b) walk_stack() return a < b end)
          walk(_G, 0)
          walk(debug.getregistry(), 0)
          walk(debug.getmetatable(''), 0)
          return pandoc.Str(#found == 0 and 'none' or table.concat(found, ','))
        end
        "#,
    );
    assert_eq!(output, "none");
}

/// A script can reach the userdata that holds the captures of a running match
/// with `debug.getlocal`. A call of its finalizer by the script, on it or on
/// another value, gives a Lua error, and the match gives its result.
#[test]
fn a_script_cannot_run_the_finalizer_of_a_capture_list() {
    let output = filter_value(
        r#"
        local reached, refused = 0, 0
        local letter = lpeg.C(lpeg.P'a')
        local p = letter
        for i = 1, 40 do p = p * letter end
        p = p * lpeg.Cmt(lpeg.P'b', function()
          for i = 1, 20 do
            local name, value = debug.getlocal(2, i)
            if not name then break end
            local mt = type(value) == 'userdata' and debug.getmetatable(value)
            local gc = type(mt) == 'table' and rawget(mt, '__gc')
            if gc then
              reached = reached + 1
              for _, target in ipairs({ value, io.stdout, {} }) do
                if not pcall(gc, target) then refused = refused + 1 end
              end
            end
          end
          return true
        end) * lpeg.C(lpeg.P'c')
        local captures = table.pack(p:match(string.rep('a', 41) .. 'bc'))
        return reached .. ' ' .. refused .. ' ' .. captures.n .. ' ' .. captures[captures.n]
        "#,
    );
    assert_eq!(output, "0 0 42 c");
}

/// A script hook can change each local of the function that it watches, also
/// a value that the host keeps there while the hook runs. The hook then runs
/// as before, and the function gives its result.
#[test]
fn a_script_hook_that_changes_the_locals_of_its_function_keeps_working() {
    let output = filter_value(
        r#"
        local changed, calls = 0, 0
        debug.sethook(function()
          calls = calls + 1
          if calls > 1 then return end
          for i = 1, 60 do
            local name, value = debug.getlocal(2, i)
            if not name then break end
            if type(value) == 'userdata' then
              debug.setlocal(2, i, 12345)
              changed = changed + 1
            end
          end
        end, '', 1)
        local sum = 0
        for i = 1, 2000 do sum = sum + i end
        debug.sethook()
        return changed .. ' ' .. sum .. ' ' .. tostring(calls > 2000)
        "#,
    );
    assert_eq!(output, "1 2001000 true");
}
