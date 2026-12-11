/*
** Guards of the `debug` library, included in `ldblib.c` before its table
** of functions (see `build.rs`).
**
** The state of a Rust function is upvalue 1 of its C closure, and `mlua`
** reads that upvalue, the metatable of a userdata, and the registry with
** no type check. A script that changes one of them makes `mlua` read freed
** or unrelated memory. Each guard below refuses one such change and calls
** the function of `ldblib.c` for each other value, in the same C frame, so
** the stack levels and the argument messages stay those of Lua.
**
** The hook of the host (the instruction limit, the deadline and the cancel
** check of `runtime.rs`) stays when a script sets or removes its own hook:
** `weavon_chain_hook` calls the hook of the host and then the hook of the
** script.
*/

static const char *const WEAVON_SCRIPT_REGISTRY = "weavon.debug.registry";
static const char *const WEAVON_DEBUG_RAW = "weavon.debug.raw";
static const char *const WEAVON_HOOKS = "weavon.debug.hooks";
static const char *const WEAVON_HOST_HOOK = "weavon.debug.host";


static int weavon_db_getupvalue (lua_State *L) {
  luaL_argcheck(L, !lua_iscfunction(L, 1), 1, "Lua function expected");
  return db_getupvalue(L);
}


static int weavon_db_setupvalue (lua_State *L) {
  luaL_argcheck(L, !lua_iscfunction(L, 1), 1, "Lua function expected");
  return db_setupvalue(L);
}


static int weavon_db_upvalueid (lua_State *L) {
  luaL_argcheck(L, !lua_iscfunction(L, 1), 1, "Lua function expected");
  return db_upvalueid(L);
}


/* A table of the script in place of the registry of the state. */
static int weavon_db_getregistry (lua_State *L) {
  luaL_getsubtable(L, LUA_REGISTRYINDEX, WEAVON_SCRIPT_REGISTRY);
  return 1;
}


/* For a userdata, the result of the base function `getmetatable`. */
static int weavon_db_getmetatable (lua_State *L) {
  luaL_checkany(L, 1);
  if (lua_type(L, 1) != LUA_TUSERDATA)
    return db_getmetatable(L);
  if (!lua_getmetatable(L, 1)) {
    lua_pushnil(L);
    return 1;
  }
  luaL_getmetafield(L, 1, "__metatable");
  return 1;
}


static int weavon_db_setmetatable (lua_State *L) {
  luaL_argcheck(L, lua_type(L, 1) != LUA_TUSERDATA, 1,
                "a userdata keeps its metatable");
  return db_setmetatable(L);
}


static int weavon_db_setuservalue (lua_State *L) {
  luaL_checktype(L, 1, LUA_TUSERDATA);
  return luaL_argerror(L, 1, "a userdata keeps its user values");
}


static int weavon_db_setlocal (lua_State *L) {
  int arg;
  lua_Debug ar;
  lua_State *L1 = getthread(L, &arg);
  int level = (int)luaL_checkinteger(L, arg + 1);
  if (lua_getstack(L1, level, &ar) && lua_getinfo(L1, "S", &ar) &&
      ar.what[0] == 'C')
    return luaL_argerror(L, arg + 1, "level is a C function");
  return db_setlocal(L);
}


/*
** The hook of one thread: the hook of the host that the script hook
** replaced, and the events of the script hook. The script hook function is
** user value 1. Records are in the weak table registry[WEAVON_HOOKS], with
** the thread as the key.
*/
typedef struct WeavonHook {
  lua_Hook host;
  int hostmask;
  int hostcount;
  int mask;
  int count;
  int pending;
} WeavonHook;


static void weavon_chain_hook (lua_State *L, lua_Debug *ar);


/* Pushes the record of the host hook, or nil. */
static const WeavonHook *weavon_host_record (lua_State *L) {
  if (lua_getfield(L, LUA_REGISTRYINDEX, WEAVON_HOST_HOOK) == LUA_TUSERDATA)
    return (const WeavonHook *)lua_touserdata(L, -1);
  return NULL;
}


/*
** Pushes the record of thread L1, or nil. With 'create', makes a missing
** record. A thread that a coroutine made copies the hook of its creator
** with no record, so a new record of such a thread takes the host hook of
** the host record.
*/
static WeavonHook *weavon_hook_record (lua_State *L, lua_State *L1,
                                       int create) {
  WeavonHook *h = NULL;
  int table;
  if (!luaL_getsubtable(L, LUA_REGISTRYINDEX, WEAVON_HOOKS)) {
    lua_pushliteral(L, "k");
    lua_setfield(L, -2, "__mode");
    lua_pushvalue(L, -1);
    lua_setmetatable(L, -2);
  }
  table = lua_gettop(L);
  checkstack(L, L1, 1);
  lua_pushthread(L1);
  lua_xmove(L1, L, 1);
  if (lua_rawget(L, table) == LUA_TUSERDATA)
    h = (WeavonHook *)lua_touserdata(L, -1);
  else if (create) {
    lua_pop(L, 1);
    h = (WeavonHook *)lua_newuserdatauv(L, sizeof(WeavonHook), 1);
    memset(h, 0, sizeof(WeavonHook));
    if (lua_gethook(L1) == weavon_chain_hook) {
      const WeavonHook *host = weavon_host_record(L);
      if (host != NULL) {
        h->host = host->host;
        h->hostmask = host->hostmask;
        h->hostcount = host->hostcount;
      }
      lua_pop(L, 1);
    }
    checkstack(L, L1, 1);
    lua_pushthread(L1);
    lua_xmove(L1, L, 1);
    lua_pushvalue(L, -2);
    lua_rawset(L, table);
  }
  lua_remove(L, table);
  return h;
}


static void weavon_save_host (lua_State *L, const WeavonHook *h) {
  WeavonHook *host = (WeavonHook *)lua_newuserdatauv(L, sizeof(WeavonHook), 0);
  memset(host, 0, sizeof(WeavonHook));
  host->host = h->host;
  host->hostmask = h->hostmask;
  host->hostcount = h->hostcount;
  lua_setfield(L, LUA_REGISTRYINDEX, WEAVON_HOST_HOOK);
}


static int weavon_event_mask (int event) {
  return event == LUA_HOOKTAILCALL ? LUA_MASKCALL : (1 << event);
}


/*
** Calls the script hook of the record at 'record', as 'hookf' does. Lua
** turns hooks off in a hook, so the hook of the host could not stop an
** endless script hook. Hooks stay on in the script hook, and
** 'weavon_in_script_hook' keeps the script hook out of its own events.
** 'luaD_pcall' sets 'allowhook' again after an error.
*/
static void weavon_script_hook (lua_State *L, lua_Debug *ar, int record) {
  static const char *const hooknames[] =
    {"call", "return", "line", "count", "tail call"};
  int oldpc = L->oldpc;
  if (lua_getiuservalue(L, record, 1) != LUA_TFUNCTION) {
    lua_pop(L, 1);
    return;
  }
  lua_pushstring(L, hooknames[(int)ar->event]);
  if (ar->currentline >= 0)
    lua_pushinteger(L, ar->currentline);
  else
    lua_pushnil(L);
  L->allowhook = 1;
  lua_call(L, 2, 0);
  L->allowhook = 0;
  L->oldpc = oldpc;
}


/* True when a script hook of thread L runs below the current call. */
static int weavon_in_script_hook (lua_State *L) {
  CallInfo *ci;
  for (ci = L->ci->previous; ci != NULL; ci = ci->previous)
    if (ci->callstatus & CIST_HOOKED)
      return 1;
  return 0;
}


/*
** The count of a thread with a host count is the host count, so the host
** check runs as often as before. A script count then runs at that step:
** each host count event adds the host count to 'pending', and the script
** hook runs once for each full script count in it.
*/
static void weavon_chain_hook (lua_State *L, lua_Debug *ar) {
  int top = lua_gettop(L);
  int bit = weavon_event_mask(ar->event);
  int calls = 0;
  lua_Hook host = NULL;
  WeavonHook *stored = weavon_hook_record(L, L, 0);
  if (stored == NULL) {
    const WeavonHook *record = weavon_host_record(L);
    if (record != NULL && (record->hostmask & bit))
      host = record->host;
  }
  else {
    if (stored->hostmask & bit)
      host = stored->host;
    if (weavon_in_script_hook(L))
      calls = 0;
    else if (ar->event != LUA_HOOKCOUNT)
      calls = (stored->mask & bit) ? 1 : 0;
    else if (!(stored->mask & LUA_MASKCOUNT))
      calls = 0;
    else if (!(stored->hostmask & LUA_MASKCOUNT))
      calls = 1;
    else {
      stored->pending += stored->hostcount;
      while (stored->pending >= stored->count) {
        stored->pending -= stored->count;
        calls++;
      }
    }
  }
  lua_settop(L, top);
  if (host != NULL)
    host(L, ar);
  if (calls > 0) {
    int record;
    weavon_hook_record(L, L, 0);
    record = lua_gettop(L);
    for (; calls > 0; calls--)
      weavon_script_hook(L, ar, record);
    lua_settop(L, top);
  }
}


/*
** Sets the hook of L1 and keeps the instructions that are left before the
** next host count event, so a script that sets a hook again and again does
** not delay the hook of the host.
*/
static void weavon_set_hook (lua_State *L1, lua_Hook hook, int mask,
                             int count, int hostmask) {
  int left = L1->hookcount;
  lua_sethook(L1, hook, mask, count);
  if (hostmask & LUA_MASKCOUNT)
    L1->hookcount = left;
}


static int weavon_db_sethook (lua_State *L) {
  int arg, mask = 0, count = 0;
  WeavonHook *h;
  lua_State *L1 = getthread(L, &arg);
  lua_Hook current = lua_gethook(L1);
  if (!lua_isnoneornil(L, arg + 1)) {
    const char *smask = luaL_checkstring(L, arg + 2);
    luaL_checktype(L, arg + 1, LUA_TFUNCTION);
    count = (int)luaL_optinteger(L, arg + 3, 0);
    mask = makemask(smask, count);
  }
  if (current != weavon_chain_hook) {
    if (mask == 0)
      return 0;
    h = weavon_hook_record(L, L1, 1);
    h->host = current;
    h->hostmask = lua_gethookmask(L1);
    h->hostcount = lua_gethookcount(L1);
    weavon_save_host(L, h);
  }
  else
    h = weavon_hook_record(L, L1, 1);
  if (mask == 0) {
    h->mask = 0;
    h->count = 0;
    lua_pushnil(L);
    lua_setiuservalue(L, -2, 1);
    weavon_set_hook(L1, h->host, h->hostmask, h->hostcount, h->hostmask);
    return 0;
  }
  lua_pushvalue(L, arg + 1);
  lua_setiuservalue(L, -2, 1);
  h->mask = mask;
  h->count = count;
  h->pending = 0;
  weavon_set_hook(L1, weavon_chain_hook, h->hostmask | mask,
                  (h->hostmask & LUA_MASKCOUNT) ? h->hostcount : count,
                  h->hostmask);
  return 0;
}


/* The script hook of the thread. The host hook is not a script hook. */
static int weavon_db_gethook (lua_State *L) {
  int arg;
  char buff[5];
  WeavonHook *h;
  lua_State *L1 = getthread(L, &arg);
  if (lua_gethook(L1) != weavon_chain_hook ||
      (h = weavon_hook_record(L, L1, 0)) == NULL || h->mask == 0) {
    luaL_pushfail(L);
    return 1;
  }
  lua_getiuservalue(L, -1, 1);
  lua_pushstring(L, unmakemask(h->mask, buff));
  lua_pushinteger(L, h->count);
  return 3;
}


/*
** The functions of `ldblib.c` with no guard, for the code of the host. A
** script cannot reach the registry, so it cannot reach this table.
*/
static void weavon_debug_raw (lua_State *L) {
  static const luaL_Reg raw[] = {
    {"getregistry", db_getregistry},
    {"getmetatable", db_getmetatable},
    {"setmetatable", db_setmetatable},
    {NULL, NULL}
  };
  luaL_newlib(L, raw);
  lua_setfield(L, LUA_REGISTRYINDEX, WEAVON_DEBUG_RAW);
}
