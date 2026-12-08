/* C bridge functions for weavon-lua:
 * - true C closures (`weavon_c_wrap`, `weavon_c_slot_wrap`) that preserve Lua
 *   caller frames across tail calls and throw arbitrary Lua error values
 *   (strings or `PandocError` userdata) directly via `lua_error`
 * - `weavon_make_pcall_traced` with exact Pandoc/HsLua traceback filtering
 * - `weavon_make_getmetatable` preserving Lua argument-error locations on tail calls
 * - `weavon_make_getenv` preserving Lua `os.getenv` error names inside `with_environment`
 *
 * Licensed under MIT OR Apache-2.0 (original Weavon code).
 */

#include "lua.h"
#include "lauxlib.h"
#include "weavon_poll.h"
#include <stdlib.h>
#include <string.h>
#if !defined(_WIN32)
#include <pwd.h>
#include <unistd.h>
#endif

static int weavon_c_dispatch(lua_State *L) {
  int nargs = lua_gettop(L);
  int nfixed = (int)lua_tointeger(L, lua_upvalueindex(1));
  int i;
  int top;
  luaL_checkstack(L, nfixed + nargs + 2, "too many arguments");
  lua_pushvalue(L, lua_upvalueindex(2));
  for (i = 0; i < nfixed; i++) {
    lua_pushvalue(L, lua_upvalueindex(3 + i));
  }
  for (i = 1; i <= nargs; i++) {
    lua_pushvalue(L, i);
  }
  lua_call(L, nfixed + nargs, LUA_MULTRET);
  top = lua_gettop(L);
  if (top > nargs && lua_toboolean(L, nargs + 1)) {
    return top - (nargs + 1);
  }
  if (top > nargs + 1) {
    lua_pushvalue(L, nargs + 2);
  } else {
    lua_pushliteral(L, "internal error: missing error value");
  }
  return lua_error(L);
}

int weavon_c_wrap(lua_State *L) {
  int total = lua_gettop(L);
  int nfixed;
  luaL_checktype(L, 1, LUA_TFUNCTION);
  nfixed = total - 1;
  if (nfixed > 16) {
    return luaL_error(L, "too many fixed arguments");
  }
  lua_pushinteger(L, nfixed);
  lua_insert(L, 1);
  lua_pushcclosure(L, weavon_c_dispatch, nfixed + 2);
  return 1;
}

static int weavon_c_slot_dispatch(lua_State *L) {
  int nargs = lua_gettop(L);
  int nfixed = (int)lua_tointeger(L, lua_upvalueindex(1));
  int i;
  int top;
  luaL_checkstack(L, nfixed + nargs + 3, "too many arguments");
  lua_pushvalue(L, lua_upvalueindex(3));
  if (lua_rawget(L, lua_upvalueindex(2)) != LUA_TFUNCTION) {
    return luaL_error(L, "internal error: inactive operation");
  }
  for (i = 0; i < nfixed; i++) {
    lua_pushvalue(L, lua_upvalueindex(4 + i));
  }
  for (i = 1; i <= nargs; i++) {
    lua_pushvalue(L, i);
  }
  lua_call(L, nfixed + nargs, LUA_MULTRET);
  top = lua_gettop(L);
  if (top > nargs && lua_toboolean(L, nargs + 1)) {
    return top - (nargs + 1);
  }
  if (top > nargs + 1) {
    lua_pushvalue(L, nargs + 2);
  } else {
    lua_pushliteral(L, "internal error: missing error value");
  }
  return lua_error(L);
}

int weavon_c_slot_wrap(lua_State *L) {
  int total = lua_gettop(L);
  int nfixed;
  luaL_checktype(L, 1, LUA_TTABLE);
  luaL_checkany(L, 2);
  nfixed = total - 2;
  if (nfixed > 16) {
    return luaL_error(L, "too many fixed arguments");
  }
  lua_pushinteger(L, nfixed);
  lua_insert(L, 1);
  lua_pushcclosure(L, weavon_c_slot_dispatch, nfixed + 3);
  return 1;
}

/* Forward declaration so weavon_msgh can identify weavon_pcall_traced frames by pointer. */
static int weavon_pcall_traced_impl(lua_State *L);

typedef struct FrameLine {
  const char *ptr;
  size_t len;
  int is_pcall_traced;
  int is_prelude;
  int is_c_frame;
  int is_tail_marker;
} FrameLine;

static int weavon_msgh(lua_State *L) {
  size_t msg_len = 0;
  const char *msg = NULL;
  const char *tb = NULL;
  size_t tb_len = 0;
  const char *pos;
  const char *end;
  FrameLine lines[128];
  int nlines = 0;
  int level = 2;
  int i;
  int prev_dropped_prelude = 0;
  luaL_Buffer b;

  if (lua_type(L, 1) == LUA_TSTRING) {
    msg = lua_tolstring(L, 1, &msg_len);
  } else if (lua_type(L, 1) == LUA_TUSERDATA) {
    /* Unwrap mlua WrappedFailure or PandocError via Rust helper upvalue 1. */
    lua_pushvalue(L, lua_upvalueindex(1));
    lua_pushvalue(L, 1);
    lua_call(L, 1, 1);
    lua_replace(L, 1);
    msg = lua_tolstring(L, 1, &msg_len);
  } else {
    msg = luaL_tolstring(L, 1, &msg_len);
    lua_replace(L, 1);
  }
  if (msg == NULL) {
    msg = "";
    msg_len = 0;
  }

  luaL_traceback(L, L, NULL, 2);
  tb = lua_tolstring(L, -1, &tb_len);

  luaL_buffinit(L, &b);
  luaL_addlstring(&b, msg, msg_len);
  luaL_addlstring(&b, "\nstack traceback:", 17);

  /* Advance past "stack traceback:" header. */
  pos = tb;
  end = tb + tb_len;
  while (pos < end && *pos != '\n') {
    pos++;
  }
  if (pos < end && *pos == '\n') {
    pos++;
  }

  while (pos < end && nlines < 128) {
    const char *nl = (const char *)memchr(pos, '\n', (size_t)(end - pos));
    size_t len = nl ? (size_t)(nl - pos) : (size_t)(end - pos);
    FrameLine *fl = &lines[nlines++];
    fl->ptr = pos;
    fl->len = len;
    fl->is_pcall_traced = 0;
    fl->is_prelude = 0;
    fl->is_c_frame = 0;
    fl->is_tail_marker = 0;

    if (len == 19 && memcmp(pos, "\t(...tail calls...)", 19) == 0) {
      fl->is_tail_marker = 1;
    } else if (len > 15 && memcmp(pos, "\t...\t(skipping ", 15) == 0) {
      int skipped = atoi(pos + 15);
      if (skipped > 0) {
        level += skipped;
      }
    } else {
      lua_Debug ar;
      if (lua_getstack(L, level, &ar)) {
        lua_getinfo(L, "fS", &ar);
        if (lua_tocfunction(L, -1) == weavon_pcall_traced_impl) {
          fl->is_pcall_traced = 1;
        }
        lua_pop(L, 1);
        if (ar.source != NULL && strcmp(ar.source, "=[weavon]") == 0) {
          fl->is_prelude = 1;
        }
      }
      if (len >= 6 && memcmp(pos, "\t[C]: ", 6) == 0) {
        fl->is_c_frame = 1;
      }
      level++;
    }

    pos = nl ? (nl + 1) : end;
  }

  for (i = 0; i < nlines; i++) {
    int next_is_prelude = (i + 1 < nlines) && lines[i + 1].is_prelude;
    int drop = lines[i].is_pcall_traced
      || lines[i].is_prelude
      || (prev_dropped_prelude && lines[i].is_tail_marker)
      || (lines[i].is_c_frame && next_is_prelude);
    prev_dropped_prelude = lines[i].is_prelude;
    if (!drop) {
      luaL_addchar(&b, '\n');
      luaL_addlstring(&b, lines[i].ptr, lines[i].len);
    }
  }
  /* If there were more than 128 lines, append any remainder verbatim. */
  if (pos < end) {
    luaL_addchar(&b, '\n');
    luaL_addlstring(&b, pos, (size_t)(end - pos));
  }

  luaL_pushresult(&b);
  return 1;
}

static int weavon_pcall_traced_impl(lua_State *L) {
  int nargs = lua_gettop(L) - 1;
  int status;
  if (nargs < 0) {
    lua_pushboolean(L, 0);
    lua_pushliteral(L, "attempt to call a nil value\nstack traceback:");
    return 2;
  }
  lua_pushvalue(L, lua_upvalueindex(1));
  lua_pushcclosure(L, weavon_msgh, 1);
  lua_insert(L, 1);
  status = lua_pcall(L, nargs, LUA_MULTRET, 1);
  if (status == LUA_OK) {
    lua_pushboolean(L, 1);
    lua_replace(L, 1);
    return lua_gettop(L);
  }
  lua_pushboolean(L, 0);
  lua_replace(L, 1);
  return 2;
}

int weavon_make_pcall_traced(lua_State *L) {
  luaL_checktype(L, 1, LUA_TFUNCTION);
  lua_pushvalue(L, 1);
  lua_pushcclosure(L, weavon_pcall_traced_impl, 1);
  return 1;
}

static int weavon_getmetatable_impl(lua_State *L) {
  luaL_checkany(L, 1);
  if (!lua_getmetatable(L, 1)) {
    lua_pushnil(L);
    return 1;
  }
  if (lua_type(L, 1) == LUA_TUSERDATA) {
    lua_pushliteral(L, "__name");
    if (lua_rawget(L, -2) == LUA_TSTRING) {
      lua_rawget(L, lua_upvalueindex(1));
      if (lua_toboolean(L, -1)) {
        lua_pushboolean(L, 1);
        return 1;
      }
      lua_pop(L, 1);
    } else {
      lua_pop(L, 1);
    }
  }
  if (luaL_getmetafield(L, 1, "__metatable") != LUA_TNIL) {
    return 1;
  }
  return 1;
}

int weavon_make_getmetatable(lua_State *L) {
  luaL_checktype(L, 1, LUA_TTABLE);
  lua_pushvalue(L, 1);
  lua_pushcclosure(L, weavon_getmetatable_impl, 1);
  return 1;
}

static int weavon_getenv_impl(lua_State *L) {
  size_t len = 0;
  luaL_checklstring(L, 1, &len);
  lua_pushvalue(L, lua_upvalueindex(1));
  lua_pushvalue(L, 1);
  lua_call(L, 1, 1);
  return 1;
}

int weavon_make_getenv(lua_State *L) {
  luaL_checktype(L, 1, LUA_TFUNCTION);
  lua_pushvalue(L, 1);
  lua_pushcclosure(L, weavon_getenv_impl, 1);
  return 1;
}

/* Resolves the current user's home directory from the OS passwd database when
 * HOME is absent from the environment (I-LUA-19). Returns the byte length
 * written (excluding the trailing NUL), or -1 if unavailable. */
int weavon_user_home(char *out, size_t cap) {
#if !defined(_WIN32)
  struct passwd pwd;
  struct passwd *res = NULL;
  char tmp[4096];
  if (getpwuid_r(getuid(), &pwd, tmp, sizeof(tmp), &res) != 0 || res == NULL || res->pw_dir == NULL) {
    return -1;
  }
  {
    size_t len = strlen(res->pw_dir);
    if (len == 0 || len + 1 > cap) {
      return -1;
    }
    memcpy(out, res->pw_dir, len + 1);
    return (int)len;
  }
#else
  (void)out;
  (void)cap;
  return -1;
#endif
}

/* Thread-local fast-path poll counter shared by Lua and LPeg C loops. */
WEAVON_TLS unsigned int weavon_poll_counter = 0;

/* Rust callbacks implemented in src/bridge.rs (never panic, never longjmp). */
extern size_t weavon_check_interrupt_rs(void *ctrl, unsigned int steps, char *buf, size_t cap);
extern size_t weavon_stopped_message_rs(void *ctrl, char *buf, size_t cap);
extern void weavon_ctrl_drop_rs(void *ctrl);

static int weavon_ctrl_key = 0;

static void *weavon_get_ctrl(lua_State *L) {
  void **slot;
  void *ctrl = NULL;
  if (!lua_checkstack(L, 2)) {
    return NULL;
  }
  lua_rawgetp(L, LUA_REGISTRYINDEX, &weavon_ctrl_key);
  slot = (void **)lua_touserdata(L, -1);
  if (slot != NULL) {
    ctrl = *slot;
  }
  lua_pop(L, 1);
  return ctrl;
}

static int weavon_ctrl_gc(lua_State *L) {
  void **slot = (void **)lua_touserdata(L, 1);
  if (slot != NULL && *slot != NULL) {
    void *ptr = *slot;
    *slot = NULL;
    weavon_ctrl_drop_rs(ptr);
  }
  return 0;
}

/* Stores an owned Rust VmControl pointer (passed as lightuserdata arg 1) in
 * LUA_REGISTRYINDEX under &weavon_ctrl_key with a __gc finalizer. Ownership
 * transfers only after all fallible Lua allocations succeed. */
int weavon_install_ctrl(lua_State *L) {
  void *ctrl = lua_touserdata(L, 1);
  void **slot;
  lua_createtable(L, 0, 1);
  lua_pushcfunction(L, weavon_ctrl_gc);
  lua_setfield(L, -2, "__gc");
  slot = (void **)lua_newuserdatauv(L, sizeof(void *), 0);
  *slot = NULL;
  lua_insert(L, -2);
  lua_setmetatable(L, -2);
  lua_pushvalue(L, -1);
  lua_rawsetp(L, LUA_REGISTRYINDEX, &weavon_ctrl_key);
  *slot = ctrl;
  lua_pop(L, 1);
  return 0;
}

static void weavon_stop_hook(lua_State *L, lua_Debug *ar) {
  char buf[512];
  size_t len = 0;
  void *ctrl = weavon_get_ctrl(L);
  (void)ar;
  if (ctrl != NULL) {
    len = weavon_stopped_message_rs(ctrl, buf, sizeof(buf));
  }
  if (len > 0) {
    lua_pushlstring(L, buf, len);
  } else {
    lua_pushliteral(L, "the script was interrupted");
  }
  lua_error(L);
}

void weavon_poll_interrupt(lua_State *L) {
  char buf[512];
  void *ctrl = weavon_get_ctrl(L);
  size_t len;
  if (ctrl == NULL) {
    return;
  }
  len = weavon_check_interrupt_rs(ctrl, 1024u, buf, sizeof(buf));
  if (len > 0) {
    lua_sethook(L, weavon_stop_hook, LUA_MASKCOUNT, 1);
    lua_pushlstring(L, buf, len);
    lua_error(L);
  }
}
