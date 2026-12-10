//! The copy of LPeg 1.1.0 in `$OUT_DIR/lpeg/`, with the changes that
//! `NOTICE.md` lists.

use std::path::Path;

use super::{patch_once, read_utf8_lf};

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
pub(super) fn generate(lpeg_dir: &Path, out: &Path) -> std::io::Result<()> {
    let folder = out.join("lpeg");
    std::fs::create_dir_all(&folder)?;
    for name in LPEG_FILES {
        let mut text = read_utf8_lf(&lpeg_dir.join(name))?;
        for (needle, replacement) in patches(name) {
            text = patch_once(&text, name, needle, replacement)?;
        }
        std::fs::write(folder.join(name), text)?;
    }
    Ok(())
}

/// The changes of one file, as pairs of the old text and the new text.
type Patches = &'static [(&'static str, &'static str)];

fn patches(name: &str) -> Patches {
    match name {
        "lptypes.h" => LPTYPES_H,
        "lptree.h" => LPTREE_H,
        "lpcode.h" => LPCODE_H,
        "lpcode.c" => LPCODE_C,
        "lptree.c" => LPTREE_C,
        "lpvm.c" => LPVM_C,
        "lpcap.c" => LPCAP_C,
        _ => &[],
    }
}

const LPTYPES_H: Patches = &[(
    "/* index, on Lua stack, for capture list */\n#define caplistidx(ptop)\t((ptop) + 2)\n\n/* index, on Lua stack, for pattern's ktable */\n#define ktableidx(ptop)\t\t((ptop) + 3)\n\n/* index, on Lua stack, for backtracking stack */\n#define stackidx(ptop)\t((ptop) + 4)\n",
    "/* index, on Lua stack, for the cache of Lua values; the code block\n   of the pattern is at (ptop) + 1 */\n#define subscacheidx(ptop)\t((ptop) + 2)\n\n/* index, on Lua stack, for capture list */\n#define caplistidx(ptop)\t((ptop) + 3)\n\n/* index, on Lua stack, for pattern's ktable */\n#define ktableidx(ptop)\t\t((ptop) + 4)\n\n/* index, on Lua stack, for backtracking stack */\n#define stackidx(ptop)\t((ptop) + 5)\n",
)];

const LPTREE_H: Patches = &[(
    "typedef struct Pattern {\n  union Instruction *code;\n  TTree tree[1];\n} Pattern;\n",
    "typedef struct Pattern {\n  TTree tree[1];\n} Pattern;\n",
)];

const LPCODE_H: Patches = &[(
    "int lp_gc (lua_State *L);\nInstruction *compile (lua_State *L, Pattern *p, uint size);\nvoid freecode (lua_State *L, Pattern *p);\n",
    "Instruction *compile (lua_State *L, Pattern *p, int idx, uint size);\nint lp_iscode (lua_State *L, int idx);\n",
)];

const LPCODE_C: Patches = &[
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
    (
        "    uint nsize = size + (size >> 1) + n;\n",
        "    lua_Integer nsize = (lua_Integer)size + (size >> 1) + n;\n",
    ),
    (
        "int fixedlen (TTree *tree) {\n",
        r#"/* the sum of two lengths, or INT_MAX when the sum is larger */
static int addlen (int len1, int len2) {
  return (len1 > INT_MAX - len2) ? INT_MAX : len1 + len2;
}


int fixedlen (TTree *tree) {
"#,
    ),
    (
        "    case TChar: case TSet: case TAny:\n      return len + 1;\n",
        "    case TChar: case TSet: case TAny:\n      return addlen(len, 1);\n",
    ),
    (
        "      return (tree->cap == sib1(tree)->cap) ? len + tree->cap : -1;\n",
        "      return (tree->cap == sib1(tree)->cap) ? addlen(len, tree->cap) : -1;\n",
    ),
    (
        "      if (n1 < 0)\n        return -1;\n      else\n        return len + n1;\n",
        "      if (n1 < 0)\n        return -1;\n      else\n        return addlen(len, n1);\n",
    ),
    (
        "      len += n1; tree = sib2(tree); goto tailcall;\n",
        "      len = addlen(len, n1); tree = sib2(tree); goto tailcall;\n",
    ),
    (
        "      if (n1 != n2 || n1 < 0)\n        return -1;\n      else\n        return len + n1;\n",
        "      if (n1 != n2 || n1 < 0)\n        return -1;\n      else\n        return addlen(len, n1);\n",
    ),
];

const LPTREE_C: Patches = &[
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

/* maximum number of nodes in a tree; the sum of two sizes fits in an int */
#define MAXTREESIZE	((lua_Integer)(INT_MAX / (int)sizeof(TTree)))


/*
** create a pattern followed by a tree with 'len' nodes. Its user value
** 1 (the 'ktable') is an empty table that new patterns share. Its user
** value 2 (the code block) is nil until the pattern is compiled.
*/
static TTree *newtree (lua_State *L, lua_Integer len) {
  Pattern *p;
  if (len < 1 || len > MAXTREESIZE)
    luaL_error(L, "pattern too large");
  p = (Pattern *)lua_newuserdatauv(L,
        offsetof(Pattern, tree) + (size_t)len * sizeof(TTree), 2);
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
    (
        r#"    if (n > 0)
      tree = nd = newtree(L, 2 * n - 1);
    else {  /* negative: code it as !(-n) */
      n = -n;
      tree = newtree(L, 2 * n);
"#,
        r#"    if (n > 0)
      tree = nd = newtree(L, 2 * (lua_Integer)n - 1);
    else {  /* negative: code it as !(-n) */
      tree = newtree(L, -2 * (lua_Integer)n);
      n = -n;  /* 'newtree' refused INT_MIN */
"#,
    ),
    (
        "        tree = newtree(L, 2 * (slen - 1) + 1);\n",
        r#"        /* a longer string gives a tree larger than MAXTREESIZE */
        lua_Integer n = (slen < (size_t)MAXTREESIZE) ? (lua_Integer)slen
                                                      : MAXTREESIZE;
        tree = newtree(L, 2 * n - 1);
"#,
    ),
    (
        "    TTree *tree = newtree(L, (n + 1) * (size1 + 1));\n",
        "    TTree *tree = newtree(L, ((lua_Integer)n + 1) * (size1 + 1));\n",
    ),
    (
        r#"    n = -n;
    /* size = (choice + seq + tree1 + true) * n, but the last has no seq */
    tree = newtree(L, n * (size1 + 3) - 1);
"#,
        r#"    /* size = (choice + seq + tree1 + true) * n, but the last has no seq */
    tree = newtree(L, -(lua_Integer)n * (size1 + 3) - 1);
    n = -n;  /* 'newtree' refused INT_MIN */
"#,
    ),
    (
        "    size += 2 + getsize(L, -1);  /* add 'TRule + TXInfo + rule' to size */\n",
        r#"    size += 2 + getsize(L, -1);  /* add 'TRule + TXInfo + rule' to size */
    if (size > MAXTREESIZE)
      luaL_error(L, "pattern too large");
"#,
    ),
];

const LPVM_C: Patches = &[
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
];

const LPCAP_C: Patches = &[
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
];
