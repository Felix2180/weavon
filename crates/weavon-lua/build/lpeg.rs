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
    std::fs::write(folder.join("weavon_lpeg.h"), WEAVON_LPEG_H)?;
    Ok(())
}

/// The bound of each recursive walk of a pattern tree, which `lptree.c`
/// implements. A walk of a tree that is too deep for the C stack gives a Lua
/// error in place of a C stack overflow.
const WEAVON_LPEG_H: &str = r#"/*
** The bound of each recursive walk of a pattern tree. Each recursive
** walker stops when the C stack of its thread has less than
** WEAVON_LPEG_RESERVE bytes left, and charges its work to the state that
** began the walk. A walker with a state raises a Lua error at a limit. A
** walker with no state stops, and the function that began the walk raises
** the error.
*/

#ifndef weavon_lpeg_h
#define weavon_lpeg_h

#include <stdint.h>

#include "lua.h"
#include "weavon_poll.h"

/*
** The stack that a walker leaves for the frames after it: the largest
** walker frame, which is the frame of 'codegrammar' with MAXRULES
** positions, and the calls that can end a walk, which are a Lua error, a
** check of the limits, and the allocator. No Lua code runs on the stack of
** a walk: a message handler gets the error in the frame of the LPeg
** function that began the walk, and no finalizer runs during a walk. Each
** value is more than ten times the largest need that a test of each walk
** measured in a clang build of its kind. The build with no optimization
** was also measured with the address sanitizer.
*/
#if defined(__OPTIMIZE__)
#define WEAVON_LPEG_RESERVE	(64 * 1024)
#else
#define WEAVON_LPEG_RESERVE	(128 * 1024)
#endif

/*
** The maximum depth of a walk when the thread gives no limits of its
** stack. 3000 levels fit a stack of 2 MiB in a build with no
** optimization, under 180 levels of C calls of Lua.
*/
#define WEAVON_LPEG_MAXDEPTH	3000

/* the depth of one call of 'codegrammar', which keeps MAXRULES positions */
#define WEAVON_LPEG_GRAMMARCOST	32

/* the reason that a walk with no state stopped */
#define WEAVON_LPEG_GO		0
#define WEAVON_LPEG_DEEP	1
#define WEAVON_LPEG_LIMIT	2

typedef struct WeavonLpegWalk {
  lua_State *L;  /* the state that began the walk */
  int depth;  /* sum of the costs of the walker calls on the C stack */
  int stop;  /* WEAVON_LPEG_GO, or why a walker stopped */
} WeavonLpegWalk;

extern int weavon_stack_limits (uintptr_t *low, uintptr_t *high);
extern int weavon_protected_call (lua_State *L,
                                  void (*f) (lua_State *L, void *ud), void *ud);
extern int weavon_charge_work_quiet (lua_State *L, unsigned int steps);

WeavonLpegWalk weavon_lpeg_begin (lua_State *L);
void weavon_lpeg_check (lua_State *L);
void weavon_lpeg_end (lua_State *L, WeavonLpegWalk saved);
int weavon_lpeg_enter (void);
void weavon_lpeg_enter_or_raise (lua_State *L, int cost);
void weavon_lpeg_leave (int cost);

#endif
"#;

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
    (
        "#include \"lpcode.h\"\n#include \"lpcset.h\"\n",
        "#include \"lpcode.h\"\n#include \"lpcset.h\"\n#include \"weavon_lpeg.h\"\n",
    ),
    (
        "int hascaptures (TTree *tree) {\n",
        r#"static int hascaptures_walk (TTree *tree);

int hascaptures (TTree *tree) {
  int result;
  if (!weavon_lpeg_enter())
    return 0;
  result = hascaptures_walk(tree);
  weavon_lpeg_leave(1);
  return result;
}

static int hascaptures_walk (TTree *tree) {
"#,
    ),
    (
        "int checkaux (TTree *tree, int pred) {\n",
        r#"static int checkaux_walk (TTree *tree, int pred);

int checkaux (TTree *tree, int pred) {
  int result;
  if (!weavon_lpeg_enter())
    return 0;
  result = checkaux_walk(tree, pred);
  weavon_lpeg_leave(1);
  return result;
}

static int checkaux_walk (TTree *tree, int pred) {
"#,
    ),
    (
        "int fixedlen (TTree *tree) {\n",
        r#"static int fixedlen_walk (TTree *tree);

int fixedlen (TTree *tree) {
  int len;
  if (!weavon_lpeg_enter())
    return 0;
  len = fixedlen_walk(tree);
  weavon_lpeg_leave(1);
  return len;
}

static int fixedlen_walk (TTree *tree) {
"#,
    ),
    (
        "static int getfirst (TTree *tree, const Charset *follow, Charset *firstset) {\n",
        r#"static int getfirst_walk (TTree *tree, const Charset *follow,
                                        Charset *firstset);

static int getfirst (TTree *tree, const Charset *follow, Charset *firstset) {
  int result;
  if (!weavon_lpeg_enter()) {
    *firstset = *fullset;
    return 1;
  }
  result = getfirst_walk(tree, follow, firstset);
  weavon_lpeg_leave(1);
  return result;
}

static int getfirst_walk (TTree *tree, const Charset *follow,
                                        Charset *firstset) {
"#,
    ),
    (
        "static int headfail (TTree *tree) {\n",
        r#"static int headfail_walk (TTree *tree);

static int headfail (TTree *tree) {
  int result;
  if (!weavon_lpeg_enter())
    return 0;
  result = headfail_walk(tree);
  weavon_lpeg_leave(1);
  return result;
}

static int headfail_walk (TTree *tree) {
"#,
    ),
    (
        "static void codegen (CompileState *compst, TTree *tree, int opt, int tt,\n                     const Charset *fl) {\n",
        r#"static void codegen_walk (CompileState *compst, TTree *tree, int opt,
                          int tt, const Charset *fl);

static void codegen (CompileState *compst, TTree *tree, int opt, int tt,
                     const Charset *fl) {
  weavon_lpeg_enter_or_raise(compst->L, 1);
  codegen_walk(compst, tree, opt, tt, fl);
  weavon_lpeg_leave(1);
}

static void codegen_walk (CompileState *compst, TTree *tree, int opt,
                          int tt, const Charset *fl) {
"#,
    ),
    (
        "static void codegrammar (CompileState *compst, TTree *grammar) {\n",
        r#"static void codegrammar_walk (CompileState *compst, TTree *grammar);

static void codegrammar (CompileState *compst, TTree *grammar) {
  weavon_lpeg_enter_or_raise(compst->L, WEAVON_LPEG_GRAMMARCOST);
  codegrammar_walk(compst, grammar);
  weavon_lpeg_leave(WEAVON_LPEG_GRAMMARCOST);
}

static void codegrammar_walk (CompileState *compst, TTree *grammar) {
"#,
    ),
    (
        "  codegen(&compst, p->tree, 0, NOINST, fullset);\n",
        "  codegen(&compst, p->tree, 0, NOINST, fullset);\n  weavon_lpeg_check(L);  /* a walker with no state stopped */\n",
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
    (
        "#include \"lptree.h\"\n#include \"lpcset.h\"\n",
        r#"#include "lptree.h"
#include "lpcset.h"
#include "weavon_lpeg.h"


/* the walk that runs on this thread */
static WEAVON_TLS WeavonLpegWalk weavon_walk;

/*
** The stack of this thread, from 'weavon_stack_low' to 'weavon_stack_high'.
** Both are 0 when the thread gives no limits.
*/
static WEAVON_TLS int weavon_stack_read;
static WEAVON_TLS uintptr_t weavon_stack_low;
static WEAVON_TLS uintptr_t weavon_stack_high;


static void readstack (void) {
  uintptr_t low, high;
  weavon_stack_read = 1;
  if (weavon_stack_limits(&low, &high) && low < high) {
    weavon_stack_low = low;
    weavon_stack_high = high;
  }
}


/*
** Return true when a walker of 'cost' must not enter. A frame that is not
** on the stack of the thread, as in a coroutine of the host, uses the
** depth of the walk.
*/
static int toodeep (int cost) {
  volatile char here = 0;
  uintptr_t at = (uintptr_t)&here;
  if (weavon_stack_low < at && at <= weavon_stack_high)
    return at - weavon_stack_low < WEAVON_LPEG_RESERVE;
  return weavon_walk.depth > WEAVON_LPEG_MAXDEPTH - cost;
}


/*
** Begin a walk at depth 0, and return the walk to give back at the end.
** No finalizer runs during a walk, so no walk begins inside another one.
*/
WeavonLpegWalk weavon_lpeg_begin (lua_State *L) {
  WeavonLpegWalk saved = weavon_walk;
  if (!weavon_stack_read)
    readstack();
  weavon_walk.L = L;
  weavon_walk.depth = 0;
  weavon_walk.stop = WEAVON_LPEG_GO;
  return saved;
}


static void raisestop (lua_State *L, int stop) {
  if (stop == WEAVON_LPEG_DEEP)
    luaL_error(L, "pattern nesting too deep");
  else if (stop == WEAVON_LPEG_LIMIT)
    weavon_throw_stopped(L);
}


/* raise the error of a walker with no state that stopped */
void weavon_lpeg_check (lua_State *L) {
  raisestop(L, weavon_walk.stop);
}


void weavon_lpeg_end (lua_State *L, WeavonLpegWalk saved) {
  int stop = weavon_walk.stop;
  weavon_walk = saved;
  raisestop(L, stop);
}


/* enter a walker with no state; return 0 when the walk must stop */
int weavon_lpeg_enter (void) {
  if (weavon_walk.stop != WEAVON_LPEG_GO)
    return 0;
  if (toodeep(1))
    weavon_walk.stop = WEAVON_LPEG_DEEP;
  else if (((++weavon_poll_counter) & 1023u) == 0u &&
           weavon_charge_work_quiet(weavon_walk.L, 1024u))
    weavon_walk.stop = WEAVON_LPEG_LIMIT;
  else {
    weavon_walk.depth++;
    return 1;
  }
  return 0;
}


void weavon_lpeg_enter_or_raise (lua_State *L, int cost) {
  if (toodeep(cost))
    weavon_walk.stop = WEAVON_LPEG_DEEP;
  weavon_lpeg_check(L);
  WEAVON_POLL(L);
  weavon_walk.depth += cost;
}


void weavon_lpeg_leave (int cost) {
  weavon_walk.depth -= cost;
}


/* 'checkaux' of 'tree' as one walk */
static int walkcheck (lua_State *L, TTree *tree, int pred) {
  WeavonLpegWalk saved = weavon_lpeg_begin(L);
  int result = checkaux(tree, pred);
  weavon_lpeg_end(L, saved);
  return result;
}


/* 'f' of 'tree' as one walk */
static int walkint (lua_State *L, int (*f) (TTree *tree), TTree *tree) {
  WeavonLpegWalk saved = weavon_lpeg_begin(L);
  int result = f(tree);
  weavon_lpeg_end(L, saved);
  return result;
}


/*
** 'f' as one walk that can raise an error. The walk runs in a protected
** call, and its error comes again from this frame. So a message handler
** runs with the stack of the caller of LPeg, and not on the C stack of
** the walk.
*/
static void walkprotected (lua_State *L, void (*f) (lua_State *L, void *ud),
                           void *ud) {
  WeavonLpegWalk saved = weavon_lpeg_begin(L);
  if (weavon_protected_call(L, f, ud) != LUA_OK) {
    weavon_walk = saved;
    lua_error(L);
  }
  weavon_lpeg_end(L, saved);
}
"#,
    ),
    (
        "static void finalfix (lua_State *L, int postable, TTree *g, TTree *t) {\n",
        r#"static void finalfix_walk (lua_State *L, int postable, TTree *g, TTree *t);

static void finalfix (lua_State *L, int postable, TTree *g, TTree *t) {
  weavon_lpeg_enter_or_raise(L, 1);
  finalfix_walk(L, postable, g, t);
  weavon_lpeg_leave(1);
}

/* the arguments of 'finalfix' as one walk */
typedef struct FixWalk {
  int postable;
  TTree *g;
  TTree *t;
} FixWalk;

static void fixwalk (lua_State *L, void *ud) {
  FixWalk *walk = (FixWalk *)ud;
  finalfix(L, walk->postable, walk->g, walk->t);
}

static void finalfix_walk (lua_State *L, int postable, TTree *g, TTree *t) {
"#,
    ),
    (
        "static void correctkeys (TTree *tree, int n) {\n",
        r#"static void correctkeys_walk (TTree *tree, int n);

static void correctkeys (TTree *tree, int n) {
  if (weavon_lpeg_enter()) {
    correctkeys_walk(tree, n);
    weavon_lpeg_leave(1);
  }
}

static void correctkeys_walk (TTree *tree, int n) {
"#,
    ),
    (
        "static int checkloops (TTree *tree) {\n",
        r#"static int checkloops_walk (TTree *tree);

static int checkloops (TTree *tree) {
  int result;
  if (!weavon_lpeg_enter())
    return 0;
  result = checkloops_walk(tree);
  weavon_lpeg_leave(1);
  return result;
}

static int checkloops_walk (TTree *tree) {
"#,
    ),
    (
        "static int verifyrule (lua_State *L, TTree *tree, unsigned short *passed,\n                                     int npassed, int nb) {\n",
        r#"static int verifyrule_walk (lua_State *L, TTree *tree,
                            unsigned short *passed, int npassed, int nb);

static int verifyrule (lua_State *L, TTree *tree, unsigned short *passed,
                                     int npassed, int nb) {
  int result;
  weavon_lpeg_enter_or_raise(L, 1);
  result = verifyrule_walk(L, tree, passed, npassed, nb);
  weavon_lpeg_leave(1);
  return result;
}

static int verifyrule_walk (lua_State *L, TTree *tree,
                            unsigned short *passed, int npassed, int nb) {
"#,
    ),
    (
        "  else if (nofail(t1) || t2->tag == TFalse)\n",
        "  else if (walkcheck(L, t1, PEnofail) || t2->tag == TFalse)\n",
    ),
    (
        "    if (nullable(tree1))\n",
        "    if (walkcheck(L, tree1, PEnullable))\n",
    ),
    (
        "  int n = fixedlen(tree1);\n",
        "  int n = walkint(L, fixedlen, tree1);\n",
    ),
    (
        "  luaL_argcheck(L, !hascaptures(tree1), 1, \"pattern have captures\");\n",
        "  luaL_argcheck(L, !walkint(L, hascaptures, tree1), 1, \"pattern have captures\");\n",
    ),
    (
        "    correctkeys(t2, n1);  /* correction for indices from p2 */\n",
        r#"    {  /* correction for indices from p2 */
      WeavonLpegWalk saved = weavon_lpeg_begin(L);
      correctkeys(t2, n1);
      weavon_lpeg_end(L, saved);
    }
"#,
    ),
    (
        "  correctkeys(stree, n);\n",
        r#"  {
    WeavonLpegWalk saved = weavon_lpeg_begin(L);
    correctkeys(stree, n);
    weavon_lpeg_end(L, saved);
  }
"#,
    ),
    (
        "  finalfix(L, frule - 1, g, sib1(g));\n",
        r#"  {
    FixWalk walk = {frule - 1, g, sib1(g)};
    walkprotected(L, fixwalk, &walk);
  }
"#,
    ),
    (
        "static void verifygrammar (lua_State *L, TTree *grammar) {\n  unsigned short passed[MAXRULES];\n  TTree *rule;\n",
        r#"static void verifygrammar_walk (lua_State *L, void *ud);

static void verifygrammar (lua_State *L, TTree *grammar) {
  walkprotected(L, verifygrammar_walk, grammar);
}

static void verifygrammar_walk (lua_State *L, void *ud) {
  TTree *grammar = (TTree *)ud;
  unsigned short passed[MAXRULES];
  TTree *rule;
"#,
    ),
    (
        r#"static Instruction *prepcompile (lua_State *L, Pattern *p, int idx) {
  lua_getuservalue(L, idx);  /* push 'ktable' (may be used by 'finalfix') */
  finalfix(L, 0, NULL, p->tree);
  lua_pop(L, 1);  /* remove 'ktable' */
  return compile(L, p, idx, getsize(L, idx));
"#,
        r#"/* the arguments of 'prepcompile' as one walk */
typedef struct CompileWalk {
  Pattern *p;
  int idx;
  Instruction *code;
} CompileWalk;

static void compilewalk (lua_State *L, void *ud) {
  CompileWalk *walk = (CompileWalk *)ud;
  lua_getuservalue(L, walk->idx);  /* push 'ktable' (may be used by 'finalfix') */
  finalfix(L, 0, NULL, walk->p->tree);
  lua_pop(L, 1);  /* remove 'ktable' */
  walk->code = compile(L, walk->p, walk->idx, getsize(L, walk->idx));
}

static Instruction *prepcompile (lua_State *L, Pattern *p, int idx) {
  CompileWalk walk = {p, idx, NULL};
  walkprotected(L, compilewalk, &walk);
  return walk.code;
"#,
    ),
    (
        "    finalfix(L, 0, NULL, tree);\n",
        r#"    FixWalk walk = {0, NULL, tree};
    walkprotected(L, fixwalk, &walk);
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
        "  if (addextra || n == 0) {  /* need extra? */\n    lua_pushlstring(",
        "  if (addextra || n == 0) {  /* need extra? */\n    luaL_checkstack(cs->L, 1, \"too many captures\");\n    lua_pushlstring(",
    ),
    (
        "      lua_pushvalue(cs->L, -(n - idx + 1));  /* get selected capture */\n",
        "      luaL_checkstack(cs->L, 1, \"too many captures\");\n      lua_pushvalue(cs->L, -(n - idx + 1));  /* get selected capture */\n",
    ),
    (
        "  if (n == 0) {  /* no capture values? */\n    lua_pushinteger(L, r - s + 1);  /* return only end position */\n    n = 1;\n  }\n  return n;\n",
        "  if (n == 0) {  /* no capture values? */\n    lua_pushinteger(L, r - s + 1);  /* return only end position */\n    n = 1;\n  }\n  weavon_lpeg_caplist_free(L, caplistidx(ptop));\n  return n;\n",
    ),
];
