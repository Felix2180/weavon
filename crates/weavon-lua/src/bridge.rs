//! Audited C bridge helpers for `weavon-lua`.
//!
//! Exposes true `lua_CFunction` closures compiled from `src/bridge.c` so that:
//! - tail calls to `pandoc.*` functions, constructors, methods, and metamethods
//!   preserve Lua caller frames in tracebacks (I-LUA-01, I-LUA-22);
//! - errors raised from Rust can be either plain Lua strings or `PandocError`
//!   userdata without `mlua` wrapping them in `WrappedFailure` (I-LUA-10, I-LUA-20);
//! - `getmetatable` and replaced `os.getenv` are C functions that preserve exact
//!   Lua argument-error formatting on tail calls (I-LUA-02, I-LUA-26).

use mlua::{Function, Lua, Table, Value};

#[allow(unsafe_code)]
mod ffi {
    unsafe extern "C-unwind" {
        pub(super) fn weavon_c_wrap(state: *mut mlua::ffi::lua_State) -> std::ffi::c_int;
        pub(super) fn weavon_c_slot_wrap(state: *mut mlua::ffi::lua_State) -> std::ffi::c_int;
        pub(super) fn weavon_make_pcall_traced(state: *mut mlua::ffi::lua_State)
        -> std::ffi::c_int;
        pub(super) fn weavon_make_getmetatable(state: *mut mlua::ffi::lua_State)
        -> std::ffi::c_int;
        pub(super) fn weavon_make_getenv(state: *mut mlua::ffi::lua_State) -> std::ffi::c_int;
    }

    unsafe extern "C" {
        pub(super) fn weavon_user_home(out: *mut std::ffi::c_char, cap: usize) -> std::ffi::c_int;
    }
}

/// Resolves the current user's home directory from the OS user database when
/// `HOME` is absent from the active Lua environment (I-LUA-19).
#[allow(unsafe_code)]
pub(crate) fn user_home_dir() -> Option<String> {
    let mut buf = [0u8; 4096];
    // SAFETY: `buf` is a writable stack buffer of length `buf.len()`, and
    // `weavon_user_home` writes at most `cap - 1` bytes plus a trailing NUL
    // and returns the byte count or `-1`.
    let len = unsafe { ffi::weavon_user_home(buf.as_mut_ptr().cast(), buf.len()) };
    if len <= 0 {
        return None;
    }
    let bytes = buf.get(..usize::try_from(len).ok()?)?;
    Some(crate::peek::text_from_bytes(bytes).into_string())
}

/// Wraps one audited `src/bridge.c` function as a Lua C function.
#[allow(unsafe_code)]
fn bridge_fn(lua: &Lua, func: mlua::ffi::lua_CFunction) -> mlua::Result<Function> {
    // SAFETY: `func` is one of the functions defined in `src/bridge.c`,
    // compiled by `build.rs` against the exact Lua 5.4.8 headers linked into
    // this crate. Each function uses only public Lua C API calls, checks stack
    // space and argument types, and raises errors only with `lua_error` /
    // `luaL_error` inside Lua's protected call boundary without unwinding
    // across any Rust frame.
    unsafe { lua.create_c_function(func) }
}

/// Installs the C bridge helpers onto `native`.
pub(crate) fn install(lua: &Lua, native: &Table) -> mlua::Result<()> {
    crate::push::set_value(
        native,
        "c_wrap",
        Value::Function(bridge_fn(lua, ffi::weavon_c_wrap)?),
    )?;
    crate::push::set_value(
        native,
        "c_slot_wrap",
        Value::Function(bridge_fn(lua, ffi::weavon_c_slot_wrap)?),
    )?;
    crate::push::set_value(
        native,
        "make_getmetatable",
        Value::Function(bridge_fn(lua, ffi::weavon_make_getmetatable)?),
    )?;
    crate::push::set_value(
        native,
        "make_getenv",
        Value::Function(bridge_fn(lua, ffi::weavon_make_getenv)?),
    )?;
    let unwrap_error = lua.create_function(|lua, value: Value| {
        let text = match value {
            Value::String(s) => return Ok(Value::String(s)),
            Value::Error(err) => crate::runtime::message(&err),
            Value::UserData(ref ud) if ud.is::<crate::log::LuaError>() => {
                if let Ok(err) = ud.borrow::<crate::log::LuaError>() {
                    return Ok(Value::String(err.0.clone()));
                }
                value.to_string()?
            }
            other => other.to_string()?,
        };
        crate::push::text(lua, &text)
    })?;
    let make_pcall = bridge_fn(lua, ffi::weavon_make_pcall_traced)?;
    let call_traced: Function = make_pcall.call(unwrap_error)?;
    crate::push::set_value(native, "call_traced", Value::Function(call_traced))?;
    Ok(())
}
