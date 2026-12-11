//! Each loop of a C function of the base, os, string, table and utf8 libraries
//! charges its turns to the limits of the state, so one call cannot run a
//! long loop past the instruction limit or the deadline.

use super::run;
use weavon_core::Error;

use crate::{INSTRUCTION_LIMIT_MESSAGE, LuaRuntime, Mode, RuntimeLimits};

/// The instrumented copies of the library files that the build compiles.
const SOURCES: [(&str, &str); 5] = [
    (
        "lbaselib.c",
        include_str!(concat!(env!("OUT_DIR"), "/lbaselib_inst.c")),
    ),
    (
        "loslib.c",
        include_str!(concat!(env!("OUT_DIR"), "/loslib_inst.c")),
    ),
    (
        "lstrlib.c",
        include_str!(concat!(env!("OUT_DIR"), "/lstrlib_inst.c")),
    ),
    (
        "ltablib.c",
        include_str!(concat!(env!("OUT_DIR"), "/ltablib_inst.c")),
    ),
    (
        "lutf8lib.c",
        include_str!(concat!(env!("OUT_DIR"), "/lutf8lib_inst.c")),
    ),
];

/// The loops with no poll, by file, function and first line. Each one runs
/// at most a small number of turns that no input changes.
const BOUNDED: [(&str, &str, &str); 14] = [
    // The names of the conversion specifiers.
    (
        "loslib.c",
        "checkoption",
        "for (; *option != '\\0' && oplen <= convlen; option += oplen) {",
    ),
    // At most LUA_MAXCAPTURES captures.
    (
        "lstrlib.c",
        "capture_to_close",
        "for (level--; level>=0; level--)",
    ),
    (
        "lstrlib.c",
        "push_captures",
        "for (i = 0; i < nlevels; i++)",
    ),
    // The digits of one number.
    (
        "lstrlib.c",
        "num2straux",
        "do {  /* add as many digits as needed */",
    ),
    ("lstrlib.c", "lua_number2strx", "for (i = 0; i < n; i++)"),
    ("lstrlib.c", "getnum", "do {"),
    // At most MAXINTSIZE bytes of one integer, or the bytes of one float.
    ("lstrlib.c", "packint", "for (i = 1; i < size; i++) {"),
    (
        "lstrlib.c",
        "packint",
        "for (i = SZINT; i < size; i++)  /* correct extra bytes */",
    ),
    ("lstrlib.c", "copywithendian", "while (size-- != 0)"),
    ("lstrlib.c", "str_pack", "while (ntoalign-- > 0)"),
    (
        "lstrlib.c",
        "unpackint",
        "for (i = limit - 1; i >= 0; i--) {",
    ),
    ("lstrlib.c", "unpackint", "for (i = limit; i < size; i++) {"),
    // The words of a clock and a time.
    (
        "ltablib.c",
        "l_randomizePivot",
        "for (i = 0; i < sof(buff); i++)",
    ),
    // At most five continuation bytes.
    (
        "lutf8lib.c",
        "utf8_decode",
        "for (; c & 0x40; c <<= 1) {  /* while it needs continuation bytes... */",
    ),
];

/// The name of the function that a line at the start of a line begins, or
/// `None` for each other line.
fn function_name(line: &str) -> Option<&str> {
    let first = line.chars().next()?;
    if first.is_whitespace() || "#/*}{".contains(first) || line.trim_end().ends_with(';') {
        return None;
    }
    let head = &line[..line.find('(')?];
    head.split_whitespace()
        .last()
        .map(|word| word.trim_start_matches('*'))
}

/// The first line of the loop that `line` begins, or `None`. The end of a
/// `do` loop is not a new loop.
fn loop_head(line: &str) -> Option<&str> {
    let text = line.trim();
    let starts = ["for (", "for(", "while (", "while(", "do {"];
    (starts.iter().any(|start| text.starts_with(start)) || text == "do").then_some(text)
}

/// A loop polls when `WEAVON_POLL` is in its first three lines. A loop that
/// a later version of Lua adds, or a loop that loses its poll, fails here.
#[test]
fn each_loop_of_a_library_function_polls_the_limits() {
    let mut unpolled = Vec::new();
    let mut bounded = Vec::new();
    for (file, source) in SOURCES {
        let lines: Vec<&str> = source.lines().collect();
        let mut function = "";
        for (index, line) in lines.iter().enumerate() {
            if let Some(name) = function_name(line) {
                function = name;
            }
            let Some(head) = loop_head(line) else {
                continue;
            };
            let end = (index + 3).min(lines.len());
            if lines[index..end]
                .iter()
                .any(|line| line.contains("WEAVON_POLL"))
            {
                continue;
            }
            if BOUNDED.contains(&(file, function, head)) {
                bounded.push((file, function, head));
            } else {
                unpolled.push(format!("{file} {function}: {head}"));
            }
        }
    }
    assert!(
        unpolled.is_empty(),
        "loops with no poll:\n{}",
        unpolled.join("\n")
    );
    let stale: Vec<_> = BOUNDED
        .iter()
        .filter(|entry| !bounded.contains(entry))
        .collect();
    assert!(stale.is_empty(), "entries that match no loop: {stale:?}");
}

/// Each call runs a loop of about a million turns over its arguments, and
/// the Lua code makes few calls. The turns of the loops stop the script at
/// the instruction limit. The restricted modes refuse a long Lua pattern
/// before the matcher runs, so the cases of the matcher run in full mode.
#[test]
fn a_long_loop_of_a_library_function_stops_at_the_instruction_limit() {
    const SETUP: &str = r#"
        local MB = 1 << 20
        local small = {}
        for i = 1, 100000 do small[i] = i end
        local continued = 'a' .. ('\x80'):rep(MB)
        "#;
    let cases = [
        (
            "string.packsize",
            Mode::Restricted,
            "local f = (' '):rep(MB) for _ = 1, 20 do string.packsize(f) end",
        ),
        (
            "string.pack",
            Mode::Restricted,
            "local f = ('x'):rep(MB) for _ = 1, 20 do string.pack(f) end",
        ),
        (
            "string.pack padding",
            Mode::Restricted,
            "for _ = 1, 20 do string.pack('c' .. MB, '') end",
        ),
        (
            "string.unpack",
            Mode::Restricted,
            "local f, d = ('x'):rep(MB), ('\\0'):rep(MB) for _ = 1, 20 do string.unpack(f, d) end",
        ),
        (
            "string.find class",
            Mode::Full,
            "local c = '[' .. ('b'):rep(MB) .. ']' for _ = 1, 10 do string.find('a', c) end",
        ),
        (
            "string.find NUL",
            Mode::Full,
            "local p = ('\\0'):rep(MB) for _ = 1, 20 do string.find('a', p) end",
        ),
        (
            "table.unpack",
            Mode::Restricted,
            "for _ = 1, 200 do table.unpack(small) end",
        ),
        (
            "utf8.offset back",
            Mode::Restricted,
            "for _ = 1, 20 do utf8.offset(continued, -1) end",
        ),
        (
            "utf8.offset forward",
            Mode::Restricted,
            "for _ = 1, 20 do utf8.offset(continued, 2) end",
        ),
        (
            "utf8.codes",
            Mode::Restricted,
            "local step = utf8.codes('a') for _ = 1, 20 do step(continued, 1) end",
        ),
        (
            "os.date",
            Mode::Full,
            "local f = ('x'):rep(MB) for _ = 1, 20 do os.date(f) end",
        ),
        (
            "tonumber",
            Mode::Restricted,
            "local s = ('1'):rep(MB) for _ = 1, 20 do tonumber(s, 2) end",
        ),
    ];
    let limits = RuntimeLimits {
        max_instructions: Some(5_000_000),
        max_memory: Some(128 << 20),
    };
    let missed: Vec<String> = cases
        .iter()
        .filter_map(|(name, mode, code)| {
            let runtime = LuaRuntime::with_limits(*mode, limits).unwrap();
            match run(&runtime, &format!("{SETUP}{code}")) {
                Err(Error::Lua(message)) if message.contains(INSTRUCTION_LIMIT_MESSAGE) => None,
                other => Some(format!("{name}: {other:?}")),
            }
        })
        .collect();
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

/// One instruction or one call can do work in proportion to the length of
/// a string or to the number of values that it moves. The cases compare,
/// hash and copy long strings, convert a long string to a number, parse
/// long chunks, and copy many varargs, results and values of a coroutine.
/// That work counts against the instruction limit.
#[test]
fn the_work_inside_one_instruction_stops_at_the_instruction_limit() {
    const SETUP: &str = r#"
        local MB = 1 << 20
        local big, other = ('x'):rep(8 * MB), ('x'):rep(8 * MB)
        local one, two = ('x'):rep(MB), ('x'):rep(MB)
        local values = {}
        for i = 1, 20000 do values[i] = i end
        "#;
    let cases = [
        (
            "equal strings",
            "for _ = 1, 300 do local _ = big == other end",
        ),
        (
            "ordered strings",
            "for _ = 1, 300 do local _ = big < other end",
        ),
        (
            "table.sort",
            "local t = {} for i = 1, 64 do t[i] = i % 2 == 0 and big or other end table.sort(t)",
        ),
        (
            "string keys",
            "local t = {[one] = true} for _ = 1, 2000 do local _ = t[two] end",
        ),
        (
            "hashed strings",
            "for i = 1, 100 do local _ = {[one .. i] = true} end",
        ),
        ("concat", "for _ = 1, 300 do local _ = big .. 'y' end"),
        (
            "number",
            "local s = ('1'):rep(MB) for _ = 1, 40 do local _ = s + 0 end",
        ),
        (
            "load",
            "local c = ('x=1 '):rep(MB // 4) for _ = 1, 5 do load(c) end",
        ),
        (
            "long string literal",
            "local c = 'return [[' .. big .. ']]' for _ = 1, 5 do load(c) end",
        ),
        (
            "varargs",
            "local function f(...) for _ = 1, 4000 do local _ = select('#', ...) end end \
             f(table.unpack(values))",
        ),
        (
            "results",
            "local function g(...) return ... end \
             local function f(...) for _ = 1, 1000 do local _ = select('#', g(...)) end end \
             f(table.unpack(values))",
        ),
        (
            "coroutine",
            "local co = coroutine.wrap(function() while true do coroutine.yield() end end) \
             local function f(...) for _ = 1, 2000 do co(...) end end \
             f(table.unpack(values))",
        ),
        (
            "table list",
            "local function f(...) for _ = 1, 2500 do local _ = {...} end end \
             f(table.unpack(values))",
        ),
        (
            "tail call",
            "local function f(n, ...) if n == 0 then return end return f(n - 1, ...) end \
             f(2500, table.unpack(values))",
        ),
    ];
    let limits = RuntimeLimits {
        max_instructions: Some(20_000_000),
        max_memory: Some(128 << 20),
    };
    let missed: Vec<String> = cases
        .iter()
        .filter_map(|(name, code)| {
            let runtime = LuaRuntime::with_limits(Mode::Restricted, limits).unwrap();
            match run(&runtime, &format!("{SETUP}{code}")) {
                Err(Error::Lua(message)) if message.contains(INSTRUCTION_LIMIT_MESSAGE) => None,
                other => Some(format!("{name}: {other:?}")),
            }
        })
        .collect();
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}
