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

#[path = "build/lpeg.rs"]
mod lpeg;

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

/// Writes `$OUT_DIR/NAME_inst.c`, the file `name` of Lua with each pair of
/// `patches` applied once.
fn instrument(
    lua_dir: &Path,
    out: &Path,
    name: &str,
    patches: &[(&str, &str)],
) -> std::io::Result<()> {
    let mut source = read_utf8_lf(&lua_dir.join(name))?;
    for (needle, replacement) in patches {
        source = patch_once(&source, name, needle, replacement)?;
    }
    let stem = name.trim_end_matches(".c");
    std::fs::write(out.join(format!("{stem}_inst.c")), source)
}

/// The check of the C stack of the thread for the C calls of Lua, in place of
/// `luaE_checkcstack` of lstate.c.
const WEAVON_CSTACK_C: &str = r#"/*
** The C stack that the C calls of Lua leave on the thread. A C call with
** less than WEAVON_CSTACK_RESERVE bytes left stops with "C stack
** overflow", as the call of LUAI_MAXCCALLS does. The message handler of
** that error runs with the stack between the two values, and a C call
** with less than WEAVON_CSTACK_ERRRESERVE bytes left raises an error in
** error handling. WEAVON_CSTACK_ERRRESERVE is more than four times the
** largest stack that a test measured from one C call of Lua to the next,
** in a clang build of its kind. The build with no optimization was also
** measured with the address sanitizer.
*/
#if defined(__OPTIMIZE__)
#define WEAVON_CSTACK_RESERVE	(128 * 1024)
#define WEAVON_CSTACK_ERRRESERVE	(64 * 1024)
#else
#define WEAVON_CSTACK_RESERVE	(512 * 1024)
#define WEAVON_CSTACK_ERRRESERVE	(256 * 1024)
#endif


/* return true when the C stack of the thread is short for a C call */
int weavon_cstack_short (void) {
  char here;
  return weavon_stack_left(&here) < WEAVON_CSTACK_RESERVE;
}


/*
** Called when 'getCcalls(L)' is larger or equal to LUAI_MAXCCALLS, or when
** the C stack of the thread is short. A short stack counts as the call of
** LUAI_MAXCCALLS, so the message handler of the error has the same room
** of calls.
*/
void luaE_checkcstack (lua_State *L) {
  char here;
  if (getCcalls(L) < LUAI_MAXCCALLS)
    L->nCcalls += LUAI_MAXCCALLS - getCcalls(L);
  if (getCcalls(L) == LUAI_MAXCCALLS)
    luaG_runerror(L, "C stack overflow");
  else if (getCcalls(L) >= (LUAI_MAXCCALLS / 10 * 11) ||
           weavon_stack_left(&here) < WEAVON_CSTACK_ERRRESERVE)
    luaD_errerr(L);  /* error while handling stack error */
}
"#;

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
        "extern size_t weavon_stack_left(const void *at);\n",
        "extern int weavon_cstack_short(void);\n",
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
        "extern WEAVON_TLS unsigned long long weavon_work_debt;\n",
        "extern unsigned long long weavon_take_debt(lua_State *L);\n",
        "#define WEAVON_DEBT_STEP 1024u\n",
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
    //    pattern matching/backtracking, plain find, gmatch, gsub, pack, packsize,
    //    unpack.
    instrument(
        lua_dir,
        out,
        "lstrlib.c",
        &[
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
            (
                "      do {  /* look for a ']' */\n        if (l_unlikely(p == ms->p_end))\n",
                "      do {  /* look for a ']' */\n        WEAVON_POLL(ms->L);\n        if (l_unlikely(p == ms->p_end))\n",
            ),
            (
                "static int matchbracketclass (int c, const char *p, const char *ec) {\n",
                "static int matchbracketclass (MatchState *ms, int c, const char *p,\n                              const char *ec) {\n",
            ),
            (
                "  while (++p < ec) {\n",
                "  while (++p < ec) {\n    WEAVON_POLL(ms->L);\n",
            ),
            (
                "      case '[': return matchbracketclass(c, p, ep-1);\n",
                "      case '[': return matchbracketclass(ms, c, p, ep-1);\n",
            ),
            (
                "            if (!matchbracketclass(uchar(previous), p, ep - 1) &&\n               matchbracketclass(uchar(*s), p, ep - 1)) {\n",
                "            if (!matchbracketclass(ms, uchar(previous), p, ep - 1) &&\n               matchbracketclass(ms, uchar(*s), p, ep - 1)) {\n",
            ),
            (
                "static int nospecials (const char *p, size_t l) {\n  size_t upto = 0;\n  do {\n",
                "static int nospecials (lua_State *L, const char *p, size_t l) {\n  size_t upto = 0;\n  do {\n    WEAVON_POLL(L);\n",
            ),
            (
                "  if (find && (lua_toboolean(L, 4) || nospecials(p, lp))) {\n",
                "  if (find && (lua_toboolean(L, 4) || nospecials(L, p, lp))) {\n",
            ),
            (
                "  luaL_buffinit(L, &b);\n  while (*fmt != '\\0') {\n",
                "  luaL_buffinit(L, &b);\n  while (*fmt != '\\0') {\n    WEAVON_POLL(L);\n",
            ),
            (
                "        while (len++ < (size_t)size)  /* pad extra space */\n          luaL_addchar(&b, LUAL_PACKPADBYTE);\n",
                "        while (len++ < (size_t)size) {  /* pad extra space */\n          WEAVON_POLL(L);\n          luaL_addchar(&b, LUAL_PACKPADBYTE);\n        }\n",
            ),
            (
                "  size_t totalsize = 0;  /* accumulate total size of result */\n  initheader(L, &h);\n  while (*fmt != '\\0') {\n",
                "  size_t totalsize = 0;  /* accumulate total size of result */\n  initheader(L, &h);\n  while (*fmt != '\\0') {\n    WEAVON_POLL(L);\n",
            ),
            (
                "  initheader(L, &h);\n  while (*fmt != '\\0') {\n    int size, ntoalign;\n    KOption opt = getdetails(&h, pos, &fmt, &size, &ntoalign);\n",
                "  initheader(L, &h);\n  while (*fmt != '\\0') {\n    WEAVON_POLL(L);\n    int size, ntoalign;\n    KOption opt = getdetails(&h, pos, &fmt, &size, &ntoalign);\n",
            ),
        ],
    )?;

    // 2. ltablib.c: table.insert, remove, move, concat, sort, pack, unpack.
    instrument(
        lua_dir,
        out,
        "ltablib.c",
        &[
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
            (
                "  for (i = n; i >= 1; i--)  /* assign elements */\n    lua_seti(L, 1, i);\n",
                "  for (i = n; i >= 1; i--) {  /* assign elements */\n    WEAVON_POLL(L);\n    lua_seti(L, 1, i);\n  }\n",
            ),
            (
                "  for (; i < e; i++) {  /* push arg[i..e - 1] (to avoid overflows) */\n",
                "  for (; i < e; i++) {  /* push arg[i..e - 1] (to avoid overflows) */\n    WEAVON_POLL(L);\n",
            ),
        ],
    )?;

    // 3. lutf8lib.c: utf8.len, codepoint, char, offset, codes.
    instrument(
        lua_dir,
        out,
        "lutf8lib.c",
        &[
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
            (
                "         do {  /* find beginning of previous character */\n",
                "         do {  /* find beginning of previous character */\n           WEAVON_POLL(L);\n",
            ),
            (
                "         do {  /* find beginning of next character */\n",
                "         do {  /* find beginning of next character */\n           WEAVON_POLL(L);\n",
            ),
            (
                "    while (iscontp(s + n)) n++;  /* go to next character */\n",
                "    while (iscontp(s + n)) { WEAVON_POLL(L); n++; }  /* go to next character */\n",
            ),
        ],
    )?;

    // 4. ldebug.c: never re-enter an xpcall message handler after a terminal stop.
    //    Pay a due debt of work (`src/weavon_debt.c`) between two instructions.
    instrument(
        lua_dir,
        out,
        "ldebug.c",
        &[
            (
                "#include \"lvm.h\"\n",
                "#include \"lvm.h\"\n#include \"weavon_poll.h\"\n",
            ),
            (
                "  if (L->errfunc != 0) {  /* is there an error handling function? */\n",
                "  if (L->errfunc != 0 && !weavon_is_stopped(L)) {  /* is there an error handling function? */\n",
            ),
            (
                "  pc++;  /* reference is always next instruction */\n  ci->u.l.savedpc = pc;  /* save 'pc' */\n",
                "  pc++;  /* reference is always next instruction */\n  ci->u.l.savedpc = pc;  /* save 'pc' */\n  if (l_unlikely(weavon_any_due()))  /* a thread has a due debt? */\n    weavon_pay_debt(L, ci);\n",
            ),
        ],
    )?;

    // 5. lfunc.c: skip user __close metamethods while unwinding a terminal stop.
    instrument(
        lua_dir,
        out,
        "lfunc.c",
        &[
            (
                "#include \"lstate.h\"\n",
                "#include \"lstate.h\"\n#include \"weavon_poll.h\"\n",
            ),
            (
                "    prepcallclosemth(L, tbc, status, yy);  /* close variable */\n    level = restorestack(L, levelrel);\n",
                "    if (!weavon_is_stopped(L)) {\n      prepcallclosemth(L, tbc, status, yy);  /* close variable */\n      level = restorestack(L, levelrel);\n    }\n",
            ),
        ],
    )?;

    // 6. lgc.c: restricted and sandboxed mode give no table a finalizer of
    //    a script (`weavon_finalizer.c`).
    instrument(
        lua_dir,
        out,
        "lgc.c",
        &[
            (
                "#include \"ltm.h\"\n",
                "#include \"ltm.h\"\n\nstatic int weavon_refuses_finalizer (lua_State *L, GCObject *o, Table *mt);\n",
            ),
            (
                "  if (tofinalize(o) ||                 /* obj. is already marked... */\n",
                "  if (tofinalize(o) ||                 /* obj. is already marked... */\n      weavon_refuses_finalizer(L, o, mt) ||\n",
            ),
        ],
    )?;

    // 7. lbaselib.c: pcall and xpcall cannot swallow a terminal stop, and
    //    `setmetatable` gives the error of the finalizer rule. print, warn and
    //    tonumber poll in their loops. A stop in the parse of `load` ends the
    //    script.
    instrument(
        lua_dir,
        out,
        "lbaselib.c",
        &[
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
            (
                "  for (i = 1; i <= n; i++) {  /* for each argument */\n",
                "  for (i = 1; i <= n; i++) {  /* for each argument */\n    WEAVON_POLL(L);\n",
            ),
            (
                "  for (i = 2; i <= n; i++)\n    luaL_checkstring(L, i);  /* make sure all arguments are strings */\n",
                "  for (i = 2; i <= n; i++) {\n    WEAVON_POLL(L);\n    luaL_checkstring(L, i);  /* make sure all arguments are strings */\n  }\n",
            ),
            (
                "  for (i = 1; i < n; i++)  /* compose warning */\n    lua_warning(L, lua_tostring(L, i), 1);\n",
                "  for (i = 1; i < n; i++) {  /* compose warning */\n    WEAVON_POLL(L);\n    lua_warning(L, lua_tostring(L, i), 1);\n  }\n",
            ),
            (
                "static const char *b_str2int (const char *s, int base, lua_Integer *pn) {\n",
                "static const char *b_str2int (lua_State *L, const char *s, int base,\n                               lua_Integer *pn) {\n",
            ),
            (
                "  do {\n    int digit = (isdigit((unsigned char)*s)) ? *s - '0'\n",
                "  do {\n    WEAVON_POLL(L);\n    int digit = (isdigit((unsigned char)*s)) ? *s - '0'\n",
            ),
            (
                "    if (b_str2int(s, (int)base, &n) == s + l) {\n",
                "    if (b_str2int(L, s, (int)base, &n) == s + l) {\n",
            ),
            (
                "  else {  /* error (message is on top of the stack) */\n    luaL_pushfail(L);\n",
                "  else {  /* error (message is on top of the stack) */\n    if (weavon_is_stopped(L))\n      return lua_error(L);  /* a stop of the parse ends the script */\n    luaL_pushfail(L);\n",
            ),
        ],
    )?;

    // 8. lcorolib.c: coroutine.resume, wrap, and close cannot swallow a terminal stop.
    instrument(
        lua_dir,
        out,
        "lcorolib.c",
        &[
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
        ],
    )?;

    // 9. ldo.c: charge large Lua stack growth and stack overflows against the
    //    work budget so repeated recursion overflows inside pcall stop promptly.
    //    A C call of Lua and a resume also stop when the C stack of the thread
    //    is short (`weavon_cstack_short` in lstate.c). The results of a call
    //    and the arguments of a tail call count each value.
    instrument(
        lua_dir,
        out,
        "ldo.c",
        &[
            (
                "#include \"ltable.h\"\n",
                "#include \"ltable.h\"\n#include \"weavon_poll.h\"\n",
            ),
            (
                "    if (l_likely(newsize <= LUAI_MAXSTACK))\n      return luaD_reallocstack(L, newsize, raiseerror);\n  }\n  /* else stack overflow */\n  /* add extra size to be able to handle the error message */\n  luaD_reallocstack(L, ERRORSTACKSIZE, raiseerror);\n  if (raiseerror)\n    luaG_runerror(L, \"stack overflow\");\n",
                "    if (l_likely(newsize <= LUAI_MAXSTACK)) {\n      int ok = luaD_reallocstack(L, newsize, raiseerror);\n      if (ok && raiseerror && newsize >= 1024) {\n        weavon_charge_work(L, (unsigned int)newsize * 64u);\n      }\n      return ok;\n    }\n  }\n  /* else stack overflow */\n  /* add extra size to be able to handle the error message */\n  luaD_reallocstack(L, ERRORSTACKSIZE, raiseerror);\n  if (raiseerror) {\n    weavon_charge_work(L, (unsigned int)LUAI_MAXSTACK * 64u);\n    luaG_runerror(L, \"stack overflow\");\n  }\n",
            ),
            (
                "  L->nCcalls += inc;\n  if (l_unlikely(getCcalls(L) >= LUAI_MAXCCALLS)) {\n",
                "  L->nCcalls += inc;\n  if (l_unlikely(getCcalls(L) >= LUAI_MAXCCALLS || weavon_cstack_short())) {\n",
            ),
            (
                "  if (getCcalls(L) >= LUAI_MAXCCALLS)\n    return resume_error(L, \"C stack overflow\", nargs);\n",
                "  if (getCcalls(L) >= LUAI_MAXCCALLS || weavon_cstack_short())\n    return resume_error(L, \"C stack overflow\", nargs);\n",
            ),
            (
                "  /* generic case */\n  firstresult = L->top.p - nres;  /* index of first result */\n",
                "  /* generic case */\n  weavon_owe(L, cast_sizet(wanted) >> 2);  /* each result moves */\n  firstresult = L->top.p - nres;  /* index of first result */\n",
            ),
            (
                "      for (i = 0; i < narg1; i++)  /* move down function and arguments */\n",
                "      weavon_owe(L, cast_sizet(narg1) >> 2);  /* each argument moves */\n      for (i = 0; i < narg1; i++)  /* move down function and arguments */\n",
            ),
        ],
    )?;

    // 10. ldblib.c: the functions of `src/debug_guard.c` take the place of
    //     each function except `traceback`.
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
    let patches: Vec<(&str, &str)> = patches
        .iter()
        .map(|(needle, replacement)| (needle.as_str(), replacement.as_str()))
        .collect();
    instrument(lua_dir, out, "ldblib.c", &patches)?;

    // 11. liolib.c: the pool of `pool.rs` closes each file that a script
    //     opened (`weavon_track_file` in `src/bridge.c`).
    instrument(
        lua_dir,
        out,
        "liolib.c",
        &[(
            "  luaL_setmetatable(L, LUA_FILEHANDLE);\n  return p;\n",
            "  luaL_setmetatable(L, LUA_FILEHANDLE);\n  weavon_track_file(L);\n  return p;\n",
        )],
    )?;

    // 12. loslib.c: a change of the locale of the process marks the state,
    //     so the pool does not use it again. The loop of `os.date` polls.
    instrument(
        lua_dir,
        out,
        "loslib.c",
        &[
            (
                "#include \"lualib.h\"\n",
                "#include \"lualib.h\"\n#include \"weavon_poll.h\"\n",
            ),
            (
                "  int op = luaL_checkoption(L, 2, \"all\", catnames);\n",
                "  int op = luaL_checkoption(L, 2, \"all\", catnames);\n  if (l != NULL)\n    weavon_taint(L);\n",
            ),
            (
                "    while (s < se) {\n",
                "    while (s < se) {\n      WEAVON_POLL(L);\n",
            ),
        ],
    )?;

    // 13. lstate.c: the C calls of Lua also stop when the C stack of the
    //     thread is short, with the error of LUAI_MAXCCALLS. A state that
    //     closes drops its debt of work.
    instrument(
        lua_dir,
        out,
        "lstate.c",
        &[
            (
                "#include \"ltm.h\"\n",
                "#include \"ltm.h\"\n#include \"weavon_poll.h\"\n",
            ),
            (
                "void luaE_checkcstack (lua_State *L) {\n  if (getCcalls(L) == LUAI_MAXCCALLS)\n    luaG_runerror(L, \"C stack overflow\");\n  else if (getCcalls(L) >= (LUAI_MAXCCALLS / 10 * 11))\n    luaD_errerr(L);  /* error while handling stack error */\n}\n",
                WEAVON_CSTACK_C,
            ),
            (
                "  L->nCcalls++;\n  if (l_unlikely(getCcalls(L) >= LUAI_MAXCCALLS))\n    luaE_checkcstack(L);\n",
                "  L->nCcalls++;\n  if (l_unlikely(getCcalls(L) >= LUAI_MAXCCALLS || weavon_cstack_short()))\n    luaE_checkcstack(L);\n",
            ),
            (
                "static void close_state (lua_State *L) {\n  global_State *g = G(L);\n",
                "static void close_state (lua_State *L) {\n  global_State *g = G(L);\n  weavon_forget_debt(g);\n",
            ),
        ],
    )?;
    // 14. lstring.c: the compare and the hash of a long string count each
    //     byte, and a new long string counts the copy of its bytes
    //     (`src/weavon_debt.c`).
    instrument(
        lua_dir,
        out,
        "lstring.c",
        &[
            (
                "  return (a == b) ||  /* same instance or... */\n    ((len == b->u.lnglen) &&  /* equal length and ... */\n     (memcmp(getlngstr(a), getlngstr(b), len) == 0));  /* equal contents */\n",
                "  if (a == b)  /* same instance? */\n    return 1;\n  if (len != b->u.lnglen)  /* different lengths? */\n    return 0;\n  weavon_add_debt(len >> 6);  /* the compare reads each byte */\n  return (memcmp(getlngstr(a), getlngstr(b), len) == 0);  /* equal contents */\n",
            ),
            (
                "    size_t len = ts->u.lnglen;\n    ts->hash = luaS_hash(getlngstr(ts), len, ts->hash);\n",
                "    size_t len = ts->u.lnglen;\n    weavon_add_debt(len);  /* the hash reads each byte */\n    ts->hash = luaS_hash(getlngstr(ts), len, ts->hash);\n",
            ),
            (
                "  TString *ts = createstrobj(L, l, LUA_VLNGSTR, G(L)->seed);\n",
                "  TString *ts = createstrobj(L, l, LUA_VLNGSTR, G(L)->seed);\n  weavon_owe(L, l >> 6);  /* the caller copies each byte */\n",
            ),
        ],
    )?;

    // 15. lvm.c: the order of two strings counts the bytes of the shorter
    //     string, and a list of a table constructor counts each value.
    instrument(
        lua_dir,
        out,
        "lvm.c",
        &[
            (
                "  size_t rl2 = tsslen(ts2);\n",
                "  size_t rl2 = tsslen(ts2);\n  weavon_add_debt(((rl1 < rl2) ? rl1 : rl2) >> 5);  /* the compare reads up to the shorter string */\n",
            ),
            (
                "        last += n;\n",
                "        weavon_owe(L, cast_sizet(n) >> 2);  /* each value moves */\n        last += n;\n",
            ),
        ],
    )?;

    // 16. lobject.c: the conversion of a string to a number counts each byte.
    instrument(
        lua_dir,
        out,
        "lobject.c",
        &[(
            "size_t luaO_str2num (const char *s, TValue *o) {\n  lua_Integer i; lua_Number n;\n  const char *e;\n",
            "size_t luaO_str2num (const char *s, TValue *o) {\n  lua_Integer i; lua_Number n;\n  const char *e;\n  weavon_add_debt(strlen(s));  /* the conversion reads each byte */\n",
        )],
    )?;

    // 17. ltm.c: a copy of varargs counts each value.
    instrument(
        lua_dir,
        out,
        "ltm.c",
        &[(
            "  for (i = 0; i < wanted && i < nextra; i++)\n    setobjs2s(L, where + i, ci->func.p - nextra + i);\n",
            "  weavon_owe(L, cast_sizet(wanted) >> 2);  /* each value moves */\n  for (i = 0; i < wanted && i < nextra; i++)\n    setobjs2s(L, where + i, ci->func.p - nextra + i);\n",
        )],
    )?;

    // 18. lapi.c: a move of values between two threads counts each value.
    instrument(
        lua_dir,
        out,
        "lapi.c",
        &[(
            "  from->top.p -= n;\n  for (i = 0; i < n; i++) {\n",
            "  from->top.p -= n;\n  weavon_owe(to, cast_sizet(n) >> 2);  /* each value moves */\n  for (i = 0; i < n; i++) {\n",
        )],
    )?;

    // 19. lzio.c: the parse counts each byte that it reads.
    instrument(
        lua_dir,
        out,
        "lzio.c",
        &[(
            "  if (buff == NULL || size == 0)\n    return EOZ;\n",
            "  if (buff == NULL || size == 0)\n    return EOZ;\n  weavon_owe(L, size);  /* the parse reads each byte */\n",
        )],
    )?;

    // 20. llex.c: the parse counts each token and pays its debt.
    instrument(
        lua_dir,
        out,
        "llex.c",
        &[(
            "void luaX_next (LexState *ls) {\n  ls->lastline = ls->linenumber;\n",
            "void luaX_next (LexState *ls) {\n  weavon_owe(ls->L, WEAVON_TOKEN_STEPS);\n  if (l_unlikely(weavon_work_debt >= WEAVON_DEBT_STEP))\n    weavon_charge_work(ls->L, 0);  /* pay the work of the parse */\n  ls->lastline = ls->linenumber;\n",
        )],
    )?;

    for file in ["weavon_debt.c", "weavon_finalizer.c"] {
        std::fs::write(out.join(file), read_utf8_lf(&Path::new("src").join(file))?)?;
    }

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
    println!("cargo:rerun-if-changed=build");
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
    lpeg::generate(lpeg, &out)?;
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
        "#include \"weavon_debt.c\"\n",
        "#include \"lzio_inst.c\"\n",
        "#include \"lctype.c\"\n",
        "#include \"lopcodes.c\"\n",
        "#include \"lmem.c\"\n",
        "#include \"lundump.c\"\n",
        "#include \"ldump.c\"\n",
        "#include \"lstate_inst.c\"\n",
        "#include \"lgc_inst.c\"\n",
        "#include \"llex_inst.c\"\n",
        "#include \"lcode.c\"\n",
        "#include \"lparser.c\"\n",
        "#include \"ldebug_inst.c\"\n",
        "#include \"lfunc_inst.c\"\n",
        "#include \"lobject_inst.c\"\n",
        "#include \"ltm_inst.c\"\n",
        "#include \"lstring_inst.c\"\n",
        "#include \"ltable.c\"\n",
        "#include \"ldo_inst.c\"\n",
        "#include \"lvm_inst.c\"\n",
        "#include \"lapi_inst.c\"\n",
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
    println!("cargo:rerun-if-changed=src/weavon_debt.c");
    println!("cargo:rerun-if-changed=src/weavon_finalizer.c");
    println!("cargo:rerun-if-changed=src/weavon_stack.c");
    build.file("src/bridge.c");
    build.file("src/weavon_stack.c");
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
