/*
** The finalizer rule of restricted and sandboxed mode, the check of a call
** from the garbage collector, the protected call of a walk of LPeg, and the
** finalizers of the close of a state.
** `build.rs` includes this file at the end of the one C file of Lua, so it
** reads the state of Lua directly.
**
** The registry key below holds the rule of a state that refuses the
** finalizers of scripts: a table with the error message at index 1, and
** with each metatable of the host whose tables can have a finalizer as a
** key. A state with no rule permits each finalizer.
*/

static const char weavon_finalizer_key = 0;


/*
** Sets the rule of the state. The arguments are the error message and the
** metatables of the host whose tables can have a finalizer.
*/
int weavon_refuse_finalizers (lua_State *L) {
  int i, n = lua_gettop(L);
  luaL_checktype(L, 1, LUA_TSTRING);
  lua_createtable(L, 1, n - 1);
  lua_pushvalue(L, 1);
  lua_rawseti(L, -2, 1);
  for (i = 2; i <= n; i++) {
    luaL_checktype(L, i, LUA_TTABLE);
    lua_pushvalue(L, i);
    lua_pushboolean(L, 1);
    lua_rawset(L, -3);
  }
  lua_rawsetp(L, LUA_REGISTRYINDEX, &weavon_finalizer_key);
  return 0;
}


/*
** True when the rule of the state refuses a finalizer for the table 'o'
** with the metatable 'mt'. A userdata keeps its finalizer: only the host
** makes userdata, and each metatable of a userdata is closed to scripts.
*/
static int weavon_refuses_finalizer (lua_State *L, GCObject *o, Table *mt) {
  TValue key;
  const TValue *rule;
  if (o->tt != LUA_VTABLE)
    return 0;
  setpvalue(&key, cast_voidp(&weavon_finalizer_key));
  rule = luaH_get(hvalue(&G(L)->l_registry), &key);
  if (!ttistable(rule))
    return 0;
  sethvalue(L, &key, mt);
  return isempty(luaH_get(hvalue(rule), &key));
}


/*
** For a call of `setmetatable` with the metatable at 'mt': pushes the error
** message and returns 1 when the rule refuses the `__gc` field of 'mt'.
*/
static int weavon_finalizer_message (lua_State *L, int mt) {
  int refused;
  if (lua_rawgetp(L, LUA_REGISTRYINDEX, &weavon_finalizer_key) != LUA_TTABLE) {
    lua_pop(L, 1);
    return 0;
  }
  lua_pushvalue(L, mt);
  refused = (lua_rawget(L, -2) == LUA_TNIL);
  lua_pop(L, 1);
  lua_pushliteral(L, "__gc");
  refused = (lua_rawget(L, mt) != LUA_TNIL) && refused;
  lua_pop(L, 1);
  if (!refused) {
    lua_pop(L, 1);
    return 0;
  }
  luaL_where(L, 1);
  lua_rawgeti(L, -2, 1);
  lua_concat(L, 2);
  return 1;
}


/*
** True when the garbage collector called the running C function as a
** finalizer. The collector marks the frame below the finalizer with
** CIST_FIN, and a call from a script has no such frame below it.
*/
int weavon_called_by_gc (lua_State *L) {
  return L->ci->previous != NULL && (L->ci->previous->callstatus & CIST_FIN);
}


/*
** Calls 'f' with 'ud' in protected mode with no message handler, in the
** frame of the running C function, so 'f' uses the stack indices of that
** frame. The collector makes no step during the call, as during a
** finalizer, so no finalizer runs on the C stack of 'f'. Returns the
** status. After an error, the error object is on the top of the stack.
*/
int weavon_protected_call (lua_State *L, void (*f) (lua_State *L, void *ud),
                           void *ud) {
  global_State *g = G(L);
  lu_byte oldgcstp = g->gcstp;
  int status;
  g->gcstp |= GCSTPGC;
  status = luaD_pcall(L, f, ud, savestack(L, L->top.p), 0);
  g->gcstp = oldgcstp;
  return status;
}


/*
** Calls each finalizer that 'lua_close' calls, as 'luaC_freeallobjects'
** does. The host calls it while it still owns the state, so a finalizer
** can call a function of the host. After it, no object gets a finalizer,
** and 'lua_close' has no finalizer to call.
*/
void weavon_close_finalizers (lua_State *L) {
  global_State *g = G(L);
  g->gcstp = GCSTPCLS;
  luaC_changemode(L, KGC_INC);
  separatetobefnz(g, 1);
  callallpendingfinalizers(L);
}
