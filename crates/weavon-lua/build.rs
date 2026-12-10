//! Compiles Lua 5.4.8 with the configuration of the oracle build.
//!
//! The Haskell package `lua` 2.3.4 compiles the same 32 C files with one
//! platform define and without `LUA_COMPAT_5_3` (ADR 11). The crate
//! `mlua-sys` has the feature `external`, so it links nothing. The same
//! library holds the 6 C files of LPeg 1.1.0 without `LPEG_DEBUG`, as the
//! reference has them (ADR 19).
//!
//! The build also compresses the Lua sources of the crate with zlib. The
//! crate decompresses each source once, when a Lua state first needs it.

use std::path::{Path, PathBuf};

/// The Lua sources that the crate embeds compressed in one solid zlib stream.
const LUA_SOURCES: [&str; 7] = [
    "src/prelude.lua",
    "src/docs.lua",
    "src/cli.lua",
    "lpeg-1.1.0/re.lua",
    "src/sandbox.lua",
    "src/restrict.lua",
    "src/state_index.lua",
];

/// Strips single-line comments and leading indentation from Lua source while
/// preserving strings (`'...'`, `"..."`, `[=[...]=]`), long comments, and exact
/// line numbers (`\n` count) so tracebacks stay identical.
fn minify_lua(source: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(source.len());
    let mut i = 0;
    let n = source.len();
    let mut line_start = true;
    while i < n {
        if line_start {
            while i < n && matches!(source[i], b' ' | b'\t') {
                i += 1;
            }
            line_start = false;
            if i >= n {
                break;
            }
        }
        let b = source[i];
        // Short string literal: `'...'` or `"..."`
        if b == b'"' || b == b'\'' {
            let quote = b;
            out.push(b);
            i += 1;
            while i < n {
                let c = source[i];
                out.push(c);
                i += 1;
                if c == b'\\' && i < n {
                    out.push(source[i]);
                    i += 1;
                } else if c == quote {
                    break;
                }
            }
            continue;
        }
        // Long bracket string `[=[...]=]`
        if b == b'['
            && let Some((eqs, after_open)) = long_bracket_open(source, i)
        {
            let start = i;
            i = after_open;
            let end = find_long_bracket_close(source, i, eqs).unwrap_or(n);
            out.extend_from_slice(&source[start..end]);
            i = end;
            continue;
        }
        // Comment `--...` or `--[=[...]=]`
        if b == b'-' && i + 1 < n && source[i + 1] == b'-' {
            if let Some((eqs, after_open)) = long_bracket_open(source, i + 2) {
                let end = find_long_bracket_close(source, after_open, eqs).unwrap_or(n);
                for &c in &source[i..end] {
                    if c == b'\n' {
                        out.push(b'\n');
                    }
                }
                i = end;
            } else {
                // Single-line comment: drop up to (but not including) `\n`.
                while i < n && source[i] != b'\n' {
                    i += 1;
                }
            }
            continue;
        }
        if b == b'\n' {
            while out.last().is_some_and(|&c| matches!(c, b' ' | b'\t')) {
                out.pop();
            }
            out.push(b'\n');
            line_start = true;
            i += 1;
            continue;
        }
        // Collapse horizontal whitespace outside strings/comments: drop it completely
        // unless both neighbors are word/digit/dot/minus characters where merging could
        // fuse identifiers, numbers, `..`, or `--` comments.
        if b == b' ' || b == b'\t' {
            while i < n && matches!(source[i], b' ' | b'\t') {
                i += 1;
            }
            let prev = out.last().copied();
            let next = source.get(i).copied();
            let need_space = match (prev, next) {
                (Some(p), Some(q)) if q != b'\n' => {
                    let is_word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
                    (is_word(p) && is_word(q))
                        || (p == b'-' && q == b'-')
                        || (p == b'.' && (q == b'.' || q.is_ascii_digit()))
                        || (p.is_ascii_digit() && q == b'.')
                        || (p == b'[' && (q == b'[' || q == b'='))
                        || (p == b']' && (q == b']' || q == b'='))
                }
                _ => false,
            };
            if need_space {
                out.push(b' ');
            }
            continue;
        }
        out.push(b);
        i += 1;
    }
    out
}

fn long_bracket_open(src: &[u8], pos: usize) -> Option<(usize, usize)> {
    if src.get(pos) != Some(&b'[') {
        return None;
    }
    let mut j = pos + 1;
    while src.get(j) == Some(&b'=') {
        j += 1;
    }
    if src.get(j) == Some(&b'[') {
        Some((j - (pos + 1), j + 1))
    } else {
        None
    }
}

fn find_long_bracket_close(src: &[u8], mut pos: usize, eqs: usize) -> Option<usize> {
    let n = src.len();
    while pos < n {
        if src[pos] == b']' {
            let mut j = pos + 1;
            let mut count = 0;
            while j < n && src[j] == b'=' && count < eqs {
                j += 1;
                count += 1;
            }
            if count == eqs && j < n && src[j] == b']' {
                return Some(j + 1);
            }
        }
        pos += 1;
    }
    None
}

/// Normalizes CRLF (`\r\n`) and lone CR (`\r`) line endings to LF (`\n`) so
/// bundled Lua scripts and `meta_tables.txt` are byte-identical on Windows
/// checkouts with `core.autocrlf=true`.
fn normalize_line_endings(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            out.push(b'\n');
            if bytes.get(i + 1) == Some(&b'\n') {
                i += 2;
            } else {
                i += 1;
            }
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

/// Writes `$OUT_DIR/chunks.bwt` with all Lua sources concatenated after u32 lengths.
fn compress_lua_sources() -> std::io::Result<()> {
    let out =
        PathBuf::from(std::env::var_os("OUT_DIR").ok_or_else(|| io_other("OUT_DIR is missing"))?);
    let mut bundle = Vec::new();
    for path in LUA_SOURCES {
        println!("cargo:rerun-if-changed={path}");
        let raw = normalize_line_endings(&std::fs::read(path)?);
        // `re.lua` is loaded without a chunk name, so Lua's error prefix quotes its
        // first line (`[string "--..."]`); keep line 1 intact when a file starts with `--`.
        let mut source = minify_lua(&raw);
        if raw.starts_with(b"--") && source.starts_with(b"\n") {
            let mut patched = Vec::with_capacity(source.len() + 2);
            patched.extend_from_slice(b"--");
            patched.extend_from_slice(&source);
            source = patched;
        }
        let len = u32::try_from(source.len()).map_err(std::io::Error::other)?;
        bundle.extend_from_slice(&len.to_le_bytes());
        bundle.extend_from_slice(&source);
    }
    println!("cargo:rerun-if-changed=src/meta_tables.txt");
    let meta_tables = normalize_line_endings(&std::fs::read("src/meta_tables.txt")?);
    let len = u32::try_from(meta_tables.len()).map_err(std::io::Error::other)?;
    bundle.extend_from_slice(&len.to_le_bytes());
    bundle.extend_from_slice(&meta_tables);
    std::fs::write(
        out.join("chunks.bwt"),
        weavon_buildutil::bwt_compress(&bundle)?,
    )?;
    Ok(())
}

fn io_other(msg: &str) -> std::io::Error {
    std::io::Error::other(msg)
}

/// Replaces `needle` with `replacement` in `src`, failing the build unless
/// `needle` appears exactly once so upstream C anchors never drift silently.
fn patch_once(src: &str, file: &str, needle: &str, replacement: &str) -> std::io::Result<String> {
    let count = src.matches(needle).count();
    if count != 1 {
        return Err(io_other(&format!(
            "instrumentation anchor in {file} matched {count} times (expected 1): {needle:?}"
        )));
    }
    Ok(src.replacen(needle, replacement, 1))
}

fn read_utf8_lf(path: &Path) -> std::io::Result<String> {
    let raw = normalize_line_endings(&std::fs::read(path)?);
    String::from_utf8(raw).map_err(std::io::Error::other)
}

/// Generates `$OUT_DIR/weavon_poll.h` and instrumented copies of Lua C files
/// whose loops can run for a long time without returning to the Lua VM.
/// The vendored files in `lua-5.4.8/` and `lpeg-1.1.0/` stay byte-identical to
/// upstream so `sources.rs` SHA-256 verification remains intact.
fn generate_instrumented_c(lua_dir: &Path, out: &Path) -> std::io::Result<()> {
    let poll_h = concat!(
        "#ifndef WEAVON_POLL_H\n",
        "#define WEAVON_POLL_H\n",
        "#include \"lua.h\"\n",
        "#include <stddef.h>\n",
        "extern void weavon_poll_interrupt(lua_State *L);\n",
        "extern void weavon_charge_work(lua_State *L, unsigned int steps);\n",
        "extern int weavon_is_stopped(lua_State *L);\n",
        "extern int weavon_called_by_gc(lua_State *L);\n",
        "extern void weavon_taint(lua_State *L);\n",
        "extern void weavon_track_file(lua_State *L);\n",
        "extern void weavon_throw_stopped(lua_State *L);\n",
        "extern void *weavon_lpeg_growcap(lua_State *L, void *capture, size_t old_copy_bytes, size_t new_bytes, int caplist_idx);\n",
        "extern void *weavon_lpeg_caplist(lua_State *L, int caplist_idx);\n",
        "extern void weavon_lpeg_caplist_free(lua_State *L, int caplist_idx);\n",
        "#if defined(_MSC_VER)\n",
        "#define WEAVON_TLS __declspec(thread)\n",
        "#elif defined(__GNUC__) || defined(__clang__)\n",
        "#define WEAVON_TLS __thread\n",
        "#else\n",
        "#define WEAVON_TLS _Thread_local\n",
        "#endif\n",
        "extern WEAVON_TLS unsigned int weavon_poll_counter;\n",
        "#define WEAVON_POLL(L) \\\n",
        "  do { \\\n",
        "    if (((++weavon_poll_counter) & 1023u) == 0u) { \\\n",
        "      weavon_poll_interrupt((L)); \\\n",
        "    } \\\n",
        "  } while (0)\n",
        "#define WEAVON_POLL_LIGHT(L) \\\n",
        "  do { \\\n",
        "    if (((++weavon_poll_counter) & 1023u) == 0u) { \\\n",
        "      weavon_charge_work((L), 16u); \\\n",
        "    } \\\n",
        "  } while (0)\n",
        "#endif\n",
    );
    std::fs::write(out.join("weavon_poll.h"), poll_h)?;

    // 1. lstrlib.c: string.sub, reverse, lower, upper, rep, byte, char, format,
    //    pattern matching/backtracking, plain find, gmatch, gsub.
    let mut lstrlib = read_utf8_lf(&lua_dir.join("lstrlib.c"))?;
    for (needle, replacement) in [
        (
            "#include \"lualib.h\"\n",
            "#include \"lualib.h\"\n#include \"weavon_poll.h\"\n",
        ),
        (
            "  if (start <= end)\n    lua_pushlstring(L, s + start - 1, (end - start) + 1);\n",
            "  if (start <= end) {\n    size_t sublen = (end - start) + 1;\n    if (sublen >= 4096u) {\n      size_t cost = sublen >> 6;\n      weavon_charge_work(L, (unsigned int)(cost > 100000000u ? 100000000u : cost));\n    }\n    lua_pushlstring(L, s + start - 1, sublen);\n  }\n",
        ),
        (
            "  for (i = 0; i < l; i++)\n    p[i] = s[l - i - 1];\n",
            "  for (i = 0; i < l; i++) {\n    WEAVON_POLL(L);\n    p[i] = s[l - i - 1];\n  }\n",
        ),
        (
            "  for (i=0; i<l; i++)\n    p[i] = tolower(uchar(s[i]));\n",
            "  for (i=0; i<l; i++) {\n    WEAVON_POLL(L);\n    p[i] = tolower(uchar(s[i]));\n  }\n",
        ),
        (
            "  for (i=0; i<l; i++)\n    p[i] = toupper(uchar(s[i]));\n",
            "  for (i=0; i<l; i++) {\n    WEAVON_POLL(L);\n    p[i] = toupper(uchar(s[i]));\n  }\n",
        ),
        (
            "    size_t totallen = (size_t)n * l + (size_t)(n - 1) * lsep;\n    luaL_Buffer b;\n",
            "    size_t totallen = (size_t)n * l + (size_t)(n - 1) * lsep;\n    luaL_Buffer b;\n    if (l > 64u && totallen >= 4096u) {\n      size_t cost = totallen >> 6;\n      weavon_charge_work(L, (unsigned int)(cost > 100000000u ? 100000000u : cost));\n    }\n",
        ),
        (
            "    while (n-- > 1) {  /* first n-1 copies (followed by separator) */\n",
            "    while (n-- > 1) {  /* first n-1 copies (followed by separator) */\n      WEAVON_POLL_LIGHT(L);\n",
        ),
        (
            "  for (i=0; i<n; i++)\n    lua_pushinteger(L, uchar(s[posi+i-1]));\n",
            "  for (i=0; i<n; i++) {\n    WEAVON_POLL(L);\n    lua_pushinteger(L, uchar(s[posi+i-1]));\n  }\n",
        ),
        (
            "  for (i=1; i<=n; i++) {\n    lua_Unsigned c = (lua_Unsigned)luaL_checkinteger(L, i);\n",
            "  for (i=1; i<=n; i++) {\n    WEAVON_POLL(L);\n    lua_Unsigned c = (lua_Unsigned)luaL_checkinteger(L, i);\n",
        ),
        (
            "  while (len--) {\n    if (*s == '\"' || *s == '\\\\' || *s == '\\n') {\n",
            "  while (len--) {\n    WEAVON_POLL(b->L);\n    if (*s == '\"' || *s == '\\\\' || *s == '\\n') {\n",
        ),
        (
            "  while (strfrmt < strfrmt_end) {\n    if (*strfrmt != L_ESC)\n",
            "  while (strfrmt < strfrmt_end) {\n    WEAVON_POLL(L);\n    if (*strfrmt != L_ESC)\n",
        ),
        (
            "    while (++s < ms->src_end) {\n",
            "    while (++s < ms->src_end) {\n      WEAVON_POLL(ms->L);\n",
        ),
        (
            "  while (singlematch(ms, s + i, p, ep))\n    i++;\n  /* keeps trying to match with the maximum repetitions */\n  while (i>=0) {\n",
            "  while (singlematch(ms, s + i, p, ep)) {\n    WEAVON_POLL(ms->L);\n    i++;\n  }\n  /* keeps trying to match with the maximum repetitions */\n  while (i>=0) {\n    WEAVON_POLL(ms->L);\n",
        ),
        (
            "static const char *min_expand (MatchState *ms, const char *s,\n                                 const char *p, const char *ep) {\n  for (;;) {\n",
            "static const char *min_expand (MatchState *ms, const char *s,\n                                 const char *p, const char *ep) {\n  for (;;) {\n    WEAVON_POLL(ms->L);\n",
        ),
        (
            "  init: /* using goto to optimize tail recursion */\n",
            "  init: /* using goto to optimize tail recursion */\n  WEAVON_POLL(ms->L);\n",
        ),
        (
            "static const char *lmemfind (const char *s1, size_t l1,\n                               const char *s2, size_t l2) {\n",
            "static const char *lmemfind (lua_State *L, const char *s1, size_t l1,\n                               const char *s2, size_t l2) {\n",
        ),
        (
            "    while (l1 > 0 && (init = (const char *)memchr(s1, *s2, l1)) != NULL) {\n",
            "    while (l1 > 0 && (init = (const char *)memchr(s1, *s2, l1)) != NULL) {\n      WEAVON_POLL(L);\n",
        ),
        (
            "    const char *s2 = lmemfind(s + init, ls - init, p, lp);\n",
            "    const char *s2 = lmemfind(L, s + init, ls - init, p, lp);\n",
        ),
        (
            "    prepstate(&ms, L, s, ls, p, lp);\n    do {\n",
            "    prepstate(&ms, L, s, ls, p, lp);\n    do {\n      WEAVON_POLL(L);\n",
        ),
        (
            "  for (src = gm->src; src <= gm->ms.src_end; src++) {\n",
            "  for (src = gm->src; src <= gm->ms.src_end; src++) {\n    WEAVON_POLL(L);\n",
        ),
        (
            "  while ((p = (char *)memchr(news, L_ESC, l)) != NULL) {\n",
            "  while ((p = (char *)memchr(news, L_ESC, l)) != NULL) {\n    WEAVON_POLL(L);\n",
        ),
        (
            "  while (n < max_s) {\n",
            "  while (n < max_s) {\n    WEAVON_POLL(L);\n",
        ),
    ] {
        lstrlib = patch_once(&lstrlib, "lstrlib.c", needle, replacement)?;
    }
    std::fs::write(out.join("lstrlib_inst.c"), lstrlib)?;

    // 2. ltablib.c: table.insert, remove, move, concat, sort.
    let mut ltablib = read_utf8_lf(&lua_dir.join("ltablib.c"))?;
    for (needle, replacement) in [
        (
            "#include \"lualib.h\"\n",
            "#include \"lualib.h\"\n#include \"weavon_poll.h\"\n",
        ),
        (
            "      for (i = e; i > pos; i--) {  /* move up elements */\n",
            "      for (i = e; i > pos; i--) {  /* move up elements */\n        WEAVON_POLL(L);\n",
        ),
        (
            "  for ( ; pos < size; pos++) {\n",
            "  for ( ; pos < size; pos++) {\n    WEAVON_POLL(L);\n",
        ),
        (
            "      for (i = 0; i < n; i++) {\n",
            "      for (i = 0; i < n; i++) {\n        WEAVON_POLL(L);\n",
        ),
        (
            "      for (i = n - 1; i >= 0; i--) {\n",
            "      for (i = n - 1; i >= 0; i--) {\n        WEAVON_POLL(L);\n",
        ),
        (
            "  for (; i < last; i++) {\n",
            "  for (; i < last; i++) {\n    WEAVON_POLL(L);\n",
        ),
        (
            "  for (;;) {\n    /* next loop: repeat ++i while a[i] < P */\n",
            "  for (;;) {\n    WEAVON_POLL(L);\n    /* next loop: repeat ++i while a[i] < P */\n",
        ),
        (
            "    while ((void)lua_geti(L, 1, ++i), sort_comp(L, -1, -2)) {\n",
            "    while ((void)lua_geti(L, 1, ++i), sort_comp(L, -1, -2)) {\n      WEAVON_POLL(L);\n",
        ),
        (
            "    while ((void)lua_geti(L, 1, --j), sort_comp(L, -3, -1)) {\n",
            "    while ((void)lua_geti(L, 1, --j), sort_comp(L, -3, -1)) {\n      WEAVON_POLL(L);\n",
        ),
        (
            "  while (lo < up) {  /* loop for tail recursion */\n",
            "  while (lo < up) {  /* loop for tail recursion */\n    WEAVON_POLL(L);\n",
        ),
    ] {
        ltablib = patch_once(&ltablib, "ltablib.c", needle, replacement)?;
    }
    std::fs::write(out.join("ltablib_inst.c"), ltablib)?;

    // 3. lutf8lib.c: utf8.len, codepoint, char, offset.
    let mut lutf8lib = read_utf8_lf(&lua_dir.join("lutf8lib.c"))?;
    for (needle, replacement) in [
        (
            "#include \"lualib.h\"\n",
            "#include \"lualib.h\"\n#include \"weavon_poll.h\"\n",
        ),
        (
            "  while (posi <= posj) {\n    const char *s1 = utf8_decode(s + posi, NULL, !lax);\n",
            "  while (posi <= posj) {\n    WEAVON_POLL(L);\n    const char *s1 = utf8_decode(s + posi, NULL, !lax);\n",
        ),
        (
            "  for (s += posi - 1; s < se;) {\n    utfint code;\n",
            "  for (s += posi - 1; s < se;) {\n    WEAVON_POLL(L);\n    utfint code;\n",
        ),
        (
            "    for (i = 1; i <= n; i++) {\n      pushutfchar(L, i);\n",
            "    for (i = 1; i <= n; i++) {\n      WEAVON_POLL(L);\n      pushutfchar(L, i);\n",
        ),
        (
            "    while (posi > 0 && iscontp(s + posi)) posi--;\n",
            "    while (posi > 0 && iscontp(s + posi)) { WEAVON_POLL(L); posi--; }\n",
        ),
        (
            "       while (n < 0 && posi > 0) {  /* move back */\n",
            "       while (n < 0 && posi > 0) {  /* move back */\n         WEAVON_POLL(L);\n",
        ),
        (
            "       while (n > 0 && posi < (lua_Integer)len) {\n",
            "       while (n > 0 && posi < (lua_Integer)len) {\n         WEAVON_POLL(L);\n",
        ),
    ] {
        lutf8lib = patch_once(&lutf8lib, "lutf8lib.c", needle, replacement)?;
    }
    std::fs::write(out.join("lutf8lib_inst.c"), lutf8lib)?;

    // 4. ldebug.c: never re-enter an xpcall message handler after a terminal stop.
    let mut ldebug = read_utf8_lf(&lua_dir.join("ldebug.c"))?;
    for (needle, replacement) in [
        (
            "#include \"lvm.h\"\n",
            "#include \"lvm.h\"\n#include \"weavon_poll.h\"\n",
        ),
        (
            "  if (L->errfunc != 0) {  /* is there an error handling function? */\n",
            "  if (L->errfunc != 0 && !weavon_is_stopped(L)) {  /* is there an error handling function? */\n",
        ),
    ] {
        ldebug = patch_once(&ldebug, "ldebug.c", needle, replacement)?;
    }
    std::fs::write(out.join("ldebug_inst.c"), ldebug)?;

    // 5. lfunc.c: skip user __close metamethods while unwinding a terminal stop.
    let mut lfunc = read_utf8_lf(&lua_dir.join("lfunc.c"))?;
    for (needle, replacement) in [
        (
            "#include \"lstate.h\"\n",
            "#include \"lstate.h\"\n#include \"weavon_poll.h\"\n",
        ),
        (
            "    prepcallclosemth(L, tbc, status, yy);  /* close variable */\n    level = restorestack(L, levelrel);\n",
            "    if (!weavon_is_stopped(L)) {\n      prepcallclosemth(L, tbc, status, yy);  /* close variable */\n      level = restorestack(L, levelrel);\n    }\n",
        ),
    ] {
        lfunc = patch_once(&lfunc, "lfunc.c", needle, replacement)?;
    }
    std::fs::write(out.join("lfunc_inst.c"), lfunc)?;

    // 6. lgc.c: restricted and sandboxed mode give no table a finalizer of
    //    a script (`weavon_finalizer.c`).
    let mut lgc = read_utf8_lf(&lua_dir.join("lgc.c"))?;
    for (needle, replacement) in [
        (
            "#include \"ltm.h\"\n",
            "#include \"ltm.h\"\n\nstatic int weavon_refuses_finalizer (lua_State *L, GCObject *o, Table *mt);\n",
        ),
        (
            "  if (tofinalize(o) ||                 /* obj. is already marked... */\n",
            "  if (tofinalize(o) ||                 /* obj. is already marked... */\n      weavon_refuses_finalizer(L, o, mt) ||\n",
        ),
    ] {
        lgc = patch_once(&lgc, "lgc.c", needle, replacement)?;
    }
    std::fs::write(out.join("lgc_inst.c"), lgc)?;

    // 7. lbaselib.c: pcall and xpcall cannot swallow a terminal stop, and
    //    `setmetatable` gives the error of the finalizer rule.
    let mut lbaselib = read_utf8_lf(&lua_dir.join("lbaselib.c"))?;
    for (needle, replacement) in [
        (
            "#include \"lualib.h\"\n",
            "#include \"lualib.h\"\n#include \"weavon_poll.h\"\n\nstatic int weavon_finalizer_message (lua_State *L, int mt);\n",
        ),
        (
            "    return luaL_error(L, \"cannot change a protected metatable\");\n  lua_settop(L, 2);\n",
            "    return luaL_error(L, \"cannot change a protected metatable\");\n  if (t == LUA_TTABLE && weavon_finalizer_message(L, 2))\n    return lua_error(L);\n  lua_settop(L, 2);\n",
        ),
        (
            "  if (l_unlikely(status != LUA_OK && status != LUA_YIELD)) {  /* error? */\n    lua_pushboolean(L, 0);  /* first result (false) */\n",
            "  if (l_unlikely(status != LUA_OK && status != LUA_YIELD)) {  /* error? */\n    if (weavon_is_stopped(L)) {\n      weavon_throw_stopped(L);\n    }\n    lua_pushboolean(L, 0);  /* first result (false) */\n",
        ),
    ] {
        lbaselib = patch_once(&lbaselib, "lbaselib.c", needle, replacement)?;
    }
    std::fs::write(out.join("lbaselib_inst.c"), lbaselib)?;

    // 8. lcorolib.c: coroutine.resume, wrap, and close cannot swallow a terminal stop.
    let mut lcorolib = read_utf8_lf(&lua_dir.join("lcorolib.c"))?;
    for (needle, replacement) in [
        (
            "#include \"lualib.h\"\n",
            "#include \"lualib.h\"\n#include \"weavon_poll.h\"\n",
        ),
        (
            "  if (l_unlikely(r < 0)) {\n    lua_pushboolean(L, 0);\n",
            "  if (l_unlikely(r < 0)) {\n    if (weavon_is_stopped(L)) {\n      weavon_throw_stopped(L);\n    }\n    lua_pushboolean(L, 0);\n",
        ),
        (
            "  if (l_unlikely(r < 0)) {  /* error? */\n    int stat = lua_status(co);\n",
            "  if (l_unlikely(r < 0)) {  /* error? */\n    if (weavon_is_stopped(L)) {\n      weavon_throw_stopped(L);\n    }\n    int stat = lua_status(co);\n",
        ),
        (
            "      else {\n        lua_pushboolean(L, 0);\n        lua_xmove(co, L, 1);  /* move error message */\n",
            "      else {\n        if (weavon_is_stopped(L)) {\n          weavon_throw_stopped(L);\n        }\n        lua_pushboolean(L, 0);\n        lua_xmove(co, L, 1);  /* move error message */\n",
        ),
    ] {
        lcorolib = patch_once(&lcorolib, "lcorolib.c", needle, replacement)?;
    }
    std::fs::write(out.join("lcorolib_inst.c"), lcorolib)?;

    // 9. ldo.c: charge large Lua stack growth and stack overflows against the
    //    work budget so repeated recursion overflows inside pcall stop promptly.
    let mut ldo = read_utf8_lf(&lua_dir.join("ldo.c"))?;
    for (needle, replacement) in [
        (
            "#include \"ltable.h\"\n",
            "#include \"ltable.h\"\n#include \"weavon_poll.h\"\n",
        ),
        (
            "    if (l_likely(newsize <= LUAI_MAXSTACK))\n      return luaD_reallocstack(L, newsize, raiseerror);\n  }\n  /* else stack overflow */\n  /* add extra size to be able to handle the error message */\n  luaD_reallocstack(L, ERRORSTACKSIZE, raiseerror);\n  if (raiseerror)\n    luaG_runerror(L, \"stack overflow\");\n",
            "    if (l_likely(newsize <= LUAI_MAXSTACK)) {\n      int ok = luaD_reallocstack(L, newsize, raiseerror);\n      if (ok && raiseerror && newsize >= 1024) {\n        weavon_charge_work(L, (unsigned int)newsize * 64u);\n      }\n      return ok;\n    }\n  }\n  /* else stack overflow */\n  /* add extra size to be able to handle the error message */\n  luaD_reallocstack(L, ERRORSTACKSIZE, raiseerror);\n  if (raiseerror) {\n    weavon_charge_work(L, (unsigned int)LUAI_MAXSTACK * 64u);\n    luaG_runerror(L, \"stack overflow\");\n  }\n",
        ),
    ] {
        ldo = patch_once(&ldo, "ldo.c", needle, replacement)?;
    }
    std::fs::write(out.join("ldo_inst.c"), ldo)?;

    // 10. ldblib.c: the functions of `src/debug_guard.c` take the place of
    //     each function except `traceback`.
    let mut ldblib = read_utf8_lf(&lua_dir.join("ldblib.c"))?;
    let guards = read_utf8_lf(Path::new("src/debug_guard.c"))?;
    let table = format!("{guards}\n\nstatic const luaL_Reg dblib[] = {{\n");
    let mut patches = Vec::new();
    for name in [
        "debug",
        "getuservalue",
        "gethook",
        "getinfo",
        "getlocal",
        "getregistry",
        "getmetatable",
        "getupvalue",
        "upvaluejoin",
        "upvalueid",
        "setuservalue",
        "sethook",
        "setlocal",
        "setmetatable",
        "setupvalue",
        "setcstacklimit",
    ] {
        patches.push((
            format!("  {{\"{name}\", db_{name}}},\n"),
            format!("  {{\"{name}\", weavon_db_{name}}},\n"),
        ));
    }
    patches.push(("static const luaL_Reg dblib[] = {\n".to_owned(), table));
    for (needle, replacement) in &patches {
        ldblib = patch_once(&ldblib, "ldblib.c", needle, replacement)?;
    }
    std::fs::write(out.join("ldblib_inst.c"), ldblib)?;

    // 11. liolib.c: the pool of `pool.rs` closes each file that a script
    //     opened (`weavon_track_file` in `src/bridge.c`).
    let liolib = patch_once(
        &read_utf8_lf(&lua_dir.join("liolib.c"))?,
        "liolib.c",
        "  luaL_setmetatable(L, LUA_FILEHANDLE);\n  return p;\n",
        "  luaL_setmetatable(L, LUA_FILEHANDLE);\n  weavon_track_file(L);\n  return p;\n",
    )?;
    std::fs::write(out.join("liolib_inst.c"), liolib)?;

    // 12. loslib.c: a change of the locale of the process marks the state,
    //     so the pool does not use it again.
    let loslib = patch_once(
        &read_utf8_lf(&lua_dir.join("loslib.c"))?,
        "loslib.c",
        "  int op = luaL_checkoption(L, 2, \"all\", catnames);\n",
        "  int op = luaL_checkoption(L, 2, \"all\", catnames);\n  if (l != NULL)\n    weavon_taint(L);\n",
    )?;
    std::fs::write(out.join("loslib_inst.c"), loslib)?;
    std::fs::write(
        out.join("weavon_finalizer.c"),
        read_utf8_lf(Path::new("src/weavon_finalizer.c"))?,
    )?;

    Ok(())
}

/// The C files of the Lua library: each `.c` file of the folder `src` of
/// `lua-5.4.8.tar.gz`, without `lua.c` and `luac.c`.
const SOURCES: [&str; 32] = [
    "lapi.c",
    "lauxlib.c",
    "lbaselib.c",
    "lcode.c",
    "lcorolib.c",
    "lctype.c",
    "ldblib.c",
    "ldebug.c",
    "ldo.c",
    "ldump.c",
    "lfunc.c",
    "lgc.c",
    "linit.c",
    "liolib.c",
    "llex.c",
    "lmathlib.c",
    "lmem.c",
    "loadlib.c",
    "lobject.c",
    "lopcodes.c",
    "loslib.c",
    "lparser.c",
    "lstate.c",
    "lstring.c",
    "lstrlib.c",
    "ltable.c",
    "ltablib.c",
    "ltm.c",
    "lundump.c",
    "lutf8lib.c",
    "lvm.c",
    "lzio.c",
];

/// The files of LPeg 1.1.0 that the build copies to `$OUT_DIR/lpeg/`.
const LPEG_FILES: [&str; 13] = [
    "lpcap.c",
    "lpcap.h",
    "lpcode.c",
    "lpcode.h",
    "lpcset.c",
    "lpcset.h",
    "lpprint.c",
    "lpprint.h",
    "lptree.c",
    "lptree.h",
    "lptypes.h",
    "lpvm.c",
    "lpvm.h",
];

/// Writes a copy of each LPeg file to `$OUT_DIR/lpeg/` with the changes that
/// `NOTICE.md` lists. A C file includes the headers of its own folder, so it
/// sees the changed headers.
fn generate_lpeg(lpeg_dir: &Path, out: &Path) -> std::io::Result<()> {
    let folder = out.join("lpeg");
    std::fs::create_dir_all(&folder)?;
    for name in LPEG_FILES {
        let mut text = read_utf8_lf(&lpeg_dir.join(name))?;
        for (needle, replacement) in lpeg_patches(name) {
            text = patch_once(&text, name, needle, replacement)?;
        }
        std::fs::write(folder.join(name), text)?;
    }
    Ok(())
}

/// The changes of one LPeg file, as pairs of the old text and the new text.
fn lpeg_patches(name: &str) -> &'static [(&'static str, &'static str)] {
    match name {
        "lptypes.h" => &[(
            "/* index, on Lua stack, for capture list */\n#define caplistidx(ptop)\t((ptop) + 2)\n\n/* index, on Lua stack, for pattern's ktable */\n#define ktableidx(ptop)\t\t((ptop) + 3)\n\n/* index, on Lua stack, for backtracking stack */\n#define stackidx(ptop)\t((ptop) + 4)\n",
            "/* index, on Lua stack, for the cache of Lua values; the code block\n   of the pattern is at (ptop) + 1 */\n#define subscacheidx(ptop)\t((ptop) + 2)\n\n/* index, on Lua stack, for capture list */\n#define caplistidx(ptop)\t((ptop) + 3)\n\n/* index, on Lua stack, for pattern's ktable */\n#define ktableidx(ptop)\t\t((ptop) + 4)\n\n/* index, on Lua stack, for backtracking stack */\n#define stackidx(ptop)\t((ptop) + 5)\n",
        )],
        "lptree.h" => &[(
            "typedef struct Pattern {\n  union Instruction *code;\n  TTree tree[1];\n} Pattern;\n",
            "typedef struct Pattern {\n  TTree tree[1];\n} Pattern;\n",
        )],
        "lpcode.h" => &[(
            "int lp_gc (lua_State *L);\nInstruction *compile (lua_State *L, Pattern *p, uint size);\nvoid freecode (lua_State *L, Pattern *p);\n",
            "Instruction *compile (lua_State *L, Pattern *p, int idx, uint size);\nint lp_iscode (lua_State *L, int idx);\n",
        )],
        "lpcode.c" => &[
            (
                "#include <limits.h>\n",
                "#include <limits.h>\n#include <string.h>\n",
            ),
            (
                "typedef struct CompileState {\n  Pattern *p;  /* pattern being compiled */\n  int ncode;  /* next position in p->code to be filled */\n",
                "typedef struct CompileState {\n  Instruction *code;  /* code being compiled, after its 'codesize' slot */\n  int slot;  /* stack index of the code block */\n  int ncode;  /* next position in 'code' to be filled */\n",
            ),
            (
                r#"static void finishrelcode (lua_State *L, Pattern *p, Instruction *block,
                                         int size) {
  if (block == NULL)
    luaL_error(L, "not enough memory");
  block->codesize = size;
  p->code = (Instruction *)block + 1;
}


/*
** Initialize array 'p->code'
*/
static void newcode (lua_State *L, Pattern *p, int size) {
  void *ud;
  Instruction *block;
  lua_Alloc f = lua_getallocf(L, &ud);
  size++;  /* slot for 'codesize' */
  block = (Instruction*) f(ud, NULL, 0, size * sizeof(Instruction));
  finishrelcode(L, p, block, size);
}


void freecode (lua_State *L, Pattern *p) {
  if (p->code != NULL) {
    void *ud;
    lua_Alloc f = lua_getallocf(L, &ud);
    uint osize = p->code[-1].codesize;
    f(ud, p->code - 1, osize * sizeof(Instruction), 0);  /* free block */
  }
}


/*
** Assume that 'nsize' is not zero and that 'p->code' already exists.
*/
static void realloccode (lua_State *L, Pattern *p, int nsize) {
  void *ud;
  lua_Alloc f = lua_getallocf(L, &ud);
  Instruction *block = p->code - 1;
  uint osize = block->codesize;
  nsize++;  /* add the 'codesize' slot to size */
  block = (Instruction*) f(ud, block, osize * sizeof(Instruction),
                                      nsize * sizeof(Instruction));
  finishrelcode(L, p, block, nsize);
}
"#,
                r#"/* the registry key of the metatable of code blocks */
static const char codemetatable = 0;


/*
** Push the metatable of code blocks. Only this file sets it, so a
** userdata with this metatable is a code block.
*/
static void pushcodemt (lua_State *L) {
  if (lua_rawgetp(L, LUA_REGISTRYINDEX, &codemetatable) != LUA_TTABLE) {
    lua_pop(L, 1);
    lua_createtable(L, 0, 1);
    lua_pushboolean(L, 0);
    lua_setfield(L, -2, "__metatable");
    lua_pushvalue(L, -1);
    lua_rawsetp(L, LUA_REGISTRYINDEX, &codemetatable);
  }
}


/*
** Check whether the value at 'idx' is a code block.
*/
int lp_iscode (lua_State *L, int idx) {
  int same;
  idx = lua_absindex(L, idx);
  if (lua_type(L, idx) != LUA_TUSERDATA || !lua_getmetatable(L, idx))
    return 0;
  pushcodemt(L);
  same = lua_rawequal(L, -1, -2);
  lua_pop(L, 2);
  return same;
}


/*
** Replace the code block at 'compst->slot' with a new block of 'nsize'
** instructions, and copy into it the instructions of the old block that
** fit. The Lua garbage collector frees the old block.
*/
static void realloccode (CompileState *compst, int nsize) {
  lua_State *L = compst->L;
  Instruction *block = (Instruction *)lua_newuserdatauv(L,
                         ((size_t)nsize + 1) * sizeof(Instruction), 0);
  pushcodemt(L);
  lua_setmetatable(L, -2);
  block->codesize = nsize + 1;  /* add the 'codesize' slot to size */
  if (compst->code != NULL) {
    int ncopy = compst->code[-1].codesize - 1;
    if (ncopy > nsize)
      ncopy = nsize;
    memcpy(block + 1, compst->code, (size_t)ncopy * sizeof(Instruction));
  }
  lua_replace(L, compst->slot);
  compst->code = block + 1;
}
"#,
            ),
            (
                "  int size = compst->p->code[-1].codesize - 1;\n",
                "  int size = compst->code[-1].codesize - 1;\n",
            ),
            (
                "    realloccode(compst->L, compst->p, nsize);\n",
                "    realloccode(compst, nsize);\n",
            ),
            (
                "#define getinstr(cs,i)\t\t((cs)->p->code[i])\n",
                "#define getinstr(cs,i)\t\t((cs)->code[i])\n",
            ),
            (
                "  int i;\n  Instruction *code = compst->p->code;\n",
                "  int i;\n  Instruction *code = compst->code;\n",
            ),
            (
                "static void peephole (CompileState *compst) {\n  Instruction *code = compst->p->code;\n",
                "static void peephole (CompileState *compst) {\n  Instruction *code = compst->code;\n",
            ),
            (
                r#"Instruction *compile (lua_State *L, Pattern *p, uint size) {
  CompileState compst;
  compst.p = p;  compst.ncode = 0;  compst.L = L;
  newcode(L, p, size/2u + 2);  /* set initial size */
  codegen(&compst, p->tree, 0, NOINST, fullset);
  addinstruction(&compst, IEnd, 0);
  realloccode(L, p, compst.ncode);  /* set final size */
  peephole(&compst);
  return p->code;
}
"#,
                r#"Instruction *compile (lua_State *L, Pattern *p, int idx, uint size) {
  CompileState compst;
  luaL_checkstack(L, 4, "not enough stack");
  lua_pushnil(L);  /* slot for the code block */
  compst.code = NULL;  compst.slot = lua_gettop(L);
  compst.ncode = 0;  compst.L = L;
  realloccode(&compst, size/2u + 2);  /* set initial size */
  codegen(&compst, p->tree, 0, NOINST, fullset);
  addinstruction(&compst, IEnd, 0);
  realloccode(&compst, compst.ncode);  /* set final size */
  peephole(&compst);
  lua_setiuservalue(L, idx, 2);  /* the pattern keeps its code block */
  return compst.code;
}
"#,
            ),
        ],
        "lptree.c" => &[
            (
                r#"/*
** create a pattern followed by a tree with 'len' nodes. Set its
** uservalue (the 'ktable') equal to its metatable. (It could be any
** empty sequence; the metatable is at hand here, so we use it.)
*/
static TTree *newtree (lua_State *L, int len) {
  size_t size = offsetof(Pattern, tree) + len * sizeof(TTree);
  Pattern *p = (Pattern *)lua_newuserdata(L, size);
  luaL_getmetatable(L, PATTERN_T);
  lua_pushvalue(L, -1);
  lua_setuservalue(L, -3);
  lua_setmetatable(L, -2);
  p->code = NULL;
  return p->tree;
}
"#,
                r#"/* the registry key of the empty 'ktable' of new patterns */
static const char emptyktable = 0;


/*
** create a pattern followed by a tree with 'len' nodes. Its user value
** 1 (the 'ktable') is an empty table that new patterns share. Its user
** value 2 (the code block) is nil until the pattern is compiled.
*/
static TTree *newtree (lua_State *L, int len) {
  size_t size = offsetof(Pattern, tree) + len * sizeof(TTree);
  Pattern *p = (Pattern *)lua_newuserdatauv(L, size, 2);
  luaL_setmetatable(L, PATTERN_T);
  if (lua_rawgetp(L, LUA_REGISTRYINDEX, &emptyktable) != LUA_TTABLE) {
    lua_pop(L, 1);
    lua_newtable(L);
    lua_pushvalue(L, -1);
    lua_rawsetp(L, LUA_REGISTRYINDEX, &emptyktable);
  }
  lua_setiuservalue(L, -2, 1);
  return p->tree;
}
"#,
            ),
            (
                "  return compile(L, p, getsize(L, idx));\n}\n",
                r#"  return compile(L, p, idx, getsize(L, idx));
}


/*
** Push the code block of the pattern 'p' at 'idx', and return its first
** instruction. Compile the pattern when it has no code block. The block
** stays on the stack, so the caller can use the instructions while the
** block is there.
*/
static Instruction *getcode (lua_State *L, Pattern *p, int idx) {
  if (lua_getiuservalue(L, idx, 2) == LUA_TNIL) {
    lua_pop(L, 1);
    prepcompile(L, p, idx);
    lua_getiuservalue(L, idx, 2);
  }
  if (!lp_iscode(L, -1))
    luaL_error(L, "the pattern has no valid code");
  return (Instruction *)lua_touserdata(L, -1) + 1;
}
"#,
            ),
            (
                "  Pattern *p = getpattern(L, 1);\n  printktable(L, 1);\n  if (p->code == NULL)  /* not compiled yet? */\n    prepcompile(L, p, 1);\n  printpatt(p->code);\n",
                "  getpattern(L, 1);\n  printktable(L, 1);\n  printpatt(getcode(L, getpattern(L, 1), 1));\n",
            ),
            (
                r#"  Instruction *code = (p->code != NULL) ? p->code : prepcompile(L, p, 1);
  const char *s = luaL_checklstring(L, SUBJIDX, &l);
  size_t i = initposition(L, l);
  int ptop = lua_gettop(L);
  luaL_argcheck(L, l < MAXINDT, SUBJIDX, "subject too long");
  lua_pushnil(L);  /* initialize subscache */
"#,
                r#"  Instruction *code;
  const char *s;
  size_t i;
  int ptop;
  getcode(L, p, 1);  /* compile the pattern before the other checks */
  lua_pop(L, 1);
  s = luaL_checklstring(L, SUBJIDX, &l);
  i = initposition(L, l);
  ptop = lua_gettop(L);
  luaL_argcheck(L, l < MAXINDT, SUBJIDX, "subject too long");
  code = getcode(L, p, 1);  /* initialize the code block */
  lua_pushnil(L);  /* initialize subscache */
"#,
            ),
            (
                "int lp_gc (lua_State *L) {\n  Pattern *p = getpattern(L, 1);\n  freecode(L, p);  /* delete code block */\n  return 0;\n}\n\n\n",
                "",
            ),
            ("  {\"__gc\", lp_gc},\n", ""),
        ],
        "lpvm.c" => &[
            (
                "#include \"lauxlib.h\"\n",
                "#include \"lauxlib.h\"\n#include \"weavon_poll.h\"\n",
            ),
            (
                "    newc = (Capture *)lua_newuserdata(L, newsize * sizeof(Capture));\n    memcpy(newc, capture, captop * sizeof(Capture));\n    *capsize = newsize;\n    lua_replace(L, caplistidx(ptop));\n    return newc;\n",
                "    newc = (Capture *)weavon_lpeg_growcap(L, capture, (size_t)captop * sizeof(Capture), (size_t)newsize * sizeof(Capture), caplistidx(ptop));\n    *capsize = newsize;\n    return newc;\n",
            ),
            (
                "  lua_pushlightuserdata(L, stackbase);\n  for (;;) {\n",
                "  lua_pushlightuserdata(L, stackbase);\n  for (;;) {\n    WEAVON_POLL(L);\n",
            ),
            (
                "      case ISpan: {\n        for (; s < e; s++) {\n",
                "      case ISpan: {\n        for (; s < e; s++) {\n          WEAVON_POLL(L);\n",
            ),
        ],
        "lpcap.c" => &[
            (
                "#include \"lauxlib.h\"\n",
                "#include \"lauxlib.h\"\n#include \"weavon_poll.h\"\n",
            ),
            (
                "  int idx = cs->ptop + 1;  /* stack index of cache for Lua values */\n",
                "  int idx = subscacheidx(cs->ptop);  /* stack index of cache for Lua values */\n",
            ),
            (
                "  if (cs->reclevel++ > MAXRECLEVEL)\n    return luaL_error(L, \"subcapture nesting too deep\");\n",
                "  if (cs->reclevel++ > MAXRECLEVEL)\n    return luaL_error(L, \"subcapture nesting too deep\");\n  WEAVON_POLL(L);\n",
            ),
            (
                "  Capture *capture = (Capture *)lua_touserdata(L, caplistidx(ptop));\n",
                "  Capture *capture = (Capture *)weavon_lpeg_caplist(L, caplistidx(ptop));\n",
            ),
            (
                "  if (n == 0) {  /* no capture values? */\n    lua_pushinteger(L, r - s + 1);  /* return only end position */\n    n = 1;\n  }\n  return n;\n",
                "  if (n == 0) {  /* no capture values? */\n    lua_pushinteger(L, r - s + 1);  /* return only end position */\n    n = 1;\n  }\n  weavon_lpeg_caplist_free(L, caplistidx(ptop));\n  return n;\n",
            ),
        ],
        _ => &[],
    }
}

/// Compiles the C code of an optimized build for size and without unwind
/// tables.
///
/// Lua and LPeg report errors with `setjmp` and `longjmp`, not with C++
/// exceptions, and `mlua` stops each Rust panic before it reaches a C
/// frame. So no unwinder walks the C frames, and the tables (about 51 KB of
/// `__compact_unwind` on macOS) are not necessary. A debug build keeps the
/// flags of `cc`.
fn optimize_for_size(build: &mut cc::Build) {
    let optimized = std::env::var("OPT_LEVEL").is_ok_and(|level| level != "0");
    if !optimized {
        return;
    }
    let compiler = build.get_compiler();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if compiler.is_like_msvc() {
        build.flag_if_supported("/O1");
        if target_env == "msvc" {
            build.flag_if_supported("/Gw");
        }
        return;
    }
    // A later `-O` flag replaces the `-O` flag of `cc`.
    if compiler.is_like_clang() {
        build.flag_if_supported("-Oz");
        if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64") {
            build.flag("-mllvm").flag("-machine-outliner-reruns=3");
            build.flag("-mllvm").flag("-homogeneous-prolog-epilog");
        }
    } else {
        build.flag_if_supported("-Os");
    }
    build.flag_if_supported("-ffunction-sections");
    build.flag_if_supported("-fdata-sections");
    build.flag_if_supported("-fmerge-all-constants");
    build.flag_if_supported("-fvisibility=hidden");
    build.flag_if_supported("-fno-math-errno");
    build.flag_if_supported("-fno-asynchronous-unwind-tables");
    build.flag_if_supported("-fno-unwind-tables");
    build.flag_if_supported("-fomit-frame-pointer");
    build.define("LUA_USE_JUMPTABLE", Some("0"));
}

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    compress_lua_sources()?;
    println!("cargo:rerun-if-changed=lua-5.4.8");
    println!("cargo:rerun-if-changed=lpeg-1.1.0");
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if arch == "wasm32" {
        return Ok(());
    }
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_features = std::env::var("CARGO_CFG_TARGET_FEATURE").unwrap_or_default();
    let crt_static = target_features
        .split(',')
        .any(|feature| feature == "crt-static");
    let folder = Path::new("lua-5.4.8");
    let mut build = cc::Build::new();
    build.include(folder).warnings(false);
    match os.as_str() {
        "macos" => {
            build.define("LUA_USE_MACOSX", None);
        }
        "linux" => {
            if target_env == "musl" && crt_static {
                build.define("LUA_USE_POSIX", None);
            } else {
                build.define("LUA_USE_LINUX", None);
            }
        }
        "freebsd" | "netbsd" | "openbsd" | "dragonfly" => {
            build.define("LUA_USE_POSIX", None);
        }
        _ => {}
    }
    // Unity build of Lua 5.4.8 (following Lua's official `one.c` amalgamation)
    // enables cross-file inlining, constant merging, dead-code elimination, and
    // cross-file machine outlining across all 32 Lua C files.
    let out =
        PathBuf::from(std::env::var_os("OUT_DIR").ok_or_else(|| io_other("OUT_DIR is missing"))?);
    let lpeg = Path::new("lpeg-1.1.0");
    generate_instrumented_c(folder, &out)?;
    generate_lpeg(lpeg, &out)?;
    build.include(&out);
    let lua_one = out.join("lua_one.c");
    let lua_one_src = concat!(
        "#define MAKE_LIB\n",
        "#define LUA_CORE\n",
        "#define LUA_LIB\n",
        "#include \"lprefix.h\"\n",
        "#include <assert.h>\n",
        "#include <ctype.h>\n",
        "#include <errno.h>\n",
        "#include <float.h>\n",
        "#include <limits.h>\n",
        "#include <locale.h>\n",
        "#include <math.h>\n",
        "#include <setjmp.h>\n",
        "#include <signal.h>\n",
        "#include <stdarg.h>\n",
        "#include <stddef.h>\n",
        "#include <stdio.h>\n",
        "#include <stdlib.h>\n",
        "#include <string.h>\n",
        "#include <time.h>\n",
        "#include \"luaconf.h\"\n",
        "#undef LUAI_FUNC\n",
        "#undef LUAI_DDEC\n",
        "#undef LUAI_DDEF\n",
        "#define LUAI_FUNC static\n",
        "#define LUAI_DDEC(dec) static dec\n",
        "#define LUAI_DDEF static\n",
        "#include \"lzio.c\"\n",
        "#include \"lctype.c\"\n",
        "#include \"lopcodes.c\"\n",
        "#include \"lmem.c\"\n",
        "#include \"lundump.c\"\n",
        "#include \"ldump.c\"\n",
        "#include \"lstate.c\"\n",
        "#include \"lgc_inst.c\"\n",
        "#include \"llex.c\"\n",
        "#include \"lcode.c\"\n",
        "#include \"lparser.c\"\n",
        "#include \"ldebug_inst.c\"\n",
        "#include \"lfunc_inst.c\"\n",
        "#include \"lobject.c\"\n",
        "#include \"ltm.c\"\n",
        "#include \"lstring.c\"\n",
        "#include \"ltable.c\"\n",
        "#include \"ldo_inst.c\"\n",
        "#include \"lvm.c\"\n",
        "#include \"lapi.c\"\n",
        "#include \"lauxlib.c\"\n",
        "#include \"lbaselib_inst.c\"\n",
        "#include \"lcorolib_inst.c\"\n",
        "#include \"ldblib_inst.c\"\n",
        "#include \"liolib_inst.c\"\n",
        "#include \"lmathlib.c\"\n",
        "#include \"loadlib.c\"\n",
        "#include \"loslib_inst.c\"\n",
        "#include \"lstrlib_inst.c\"\n",
        "#include \"ltablib_inst.c\"\n",
        "#include \"lutf8lib_inst.c\"\n",
        "#include \"linit.c\"\n",
        "#include \"weavon_finalizer.c\"\n",
    );
    std::fs::write(&lua_one, lua_one_src)?;
    let _ = SOURCES;
    build.file(&lua_one);
    let lpeg_one = out.join("lpeg_one.c");
    let lpeg_one_src = concat!(
        "#include \"lpeg/lpcap.c\"\n",
        "#include \"lpeg/lpcode.c\"\n",
        "#include \"lpeg/lpcset.c\"\n",
        "#include \"lpeg/lpprint.c\"\n",
        "#include \"lpeg/lptree.c\"\n",
        "#define findopen lpvm_findopen\n",
        "#include \"lpeg/lpvm.c\"\n",
        "#undef findopen\n",
    );
    std::fs::write(&lpeg_one, lpeg_one_src)?;
    build.file(&lpeg_one);
    println!("cargo:rerun-if-changed=src/bridge.c");
    println!("cargo:rerun-if-changed=src/debug_guard.c");
    println!("cargo:rerun-if-changed=src/weavon_finalizer.c");
    build.file("src/bridge.c");
    optimize_for_size(&mut build);
    // rustc puts the archive directly after the rlib of this crate, before
    // the rlib of `mlua-sys`. A single-pass linker such as GNU `ld` then
    // drops `linit.o` and the `l*lib.o` files, because only `mlua-sys` uses
    // them (issue #2). `+whole-archive` keeps each object of the archive, so
    // the order of the rlibs has no effect.
    build.link_lib_modifier("+whole-archive");
    build.compile("weavonlua54");
    Ok(())
}
