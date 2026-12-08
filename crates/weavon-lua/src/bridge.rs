//! Audited C bridge helpers for `weavon-lua`.
//!
//! Exposes true `lua_CFunction` closures compiled from `src/bridge.c` so that:
//! - tail calls to `pandoc.*` functions, constructors, methods, and metamethods
//!   preserve Lua caller frames in tracebacks (I-LUA-01, I-LUA-22);
//! - errors raised from Rust can be either plain Lua strings or `PandocError`
//!   userdata without `mlua` wrapping them in `WrappedFailure` (I-LUA-10, I-LUA-20);
//! - `getmetatable` and replaced `os.getenv` are C functions that preserve exact
//!   Lua argument-error formatting on tail calls (I-LUA-02, I-LUA-26).

use std::ffi::{c_char, c_uint, c_void};
use std::rc::Rc;

use mlua::{Function, LightUserData, Lua, Table, Value};

use crate::runtime::VmControl;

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
        pub(super) fn weavon_install_ctrl(state: *mut mlua::ffi::lua_State) -> std::ffi::c_int;
    }

    unsafe extern "C" {
        pub(super) fn weavon_user_home(out: *mut std::ffi::c_char, cap: usize) -> std::ffi::c_int;
    }
}

#[allow(unsafe_code)]
unsafe fn write_to_c_buf(msg: &str, buf: *mut c_char, cap: usize) -> usize {
    if buf.is_null() || cap == 0 {
        return 0;
    }
    let bytes = msg.as_bytes();
    let mut len = bytes.len().min(cap);
    while len > 0 && !msg.is_char_boundary(len) {
        len -= 1;
    }
    // SAFETY: `buf` is a valid writable buffer of at least `cap` bytes supplied by
    // `bridge.c`, and `len <= cap`.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf.cast::<u8>(), len);
    }
    len
}

/// Polled from C loops in `lstrlib.c`, `ltablib.c`, `lpvm.c`, and `lpcap.c`.
/// Never panics and never invokes Lua `longjmp`; returns the length of the
/// interrupt message written to `buf`, or `0` to continue.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn weavon_check_interrupt_rs(
    ctrl: *mut c_void,
    steps: c_uint,
    buf: *mut c_char,
    cap: usize,
) -> usize {
    if ctrl.is_null() {
        return 0;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `ctrl` is an active `Rc<VmControl>` pointer owned by Lua's
        // registry userdata until `__gc` runs on `lua_close`.
        let control = unsafe { &*(ctrl as *const VmControl) };
        match control.tick(u64::from(steps)) {
            Some(msg) => unsafe { write_to_c_buf(&msg, buf, cap) },
            None => 0,
        }
    }));
    result.unwrap_or(0)
}

/// Returns the already-recorded interrupt or fatal message for the 1-instruction
/// C stop hook (`weavon_stop_hook`).
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn weavon_stopped_message_rs(
    ctrl: *mut c_void,
    buf: *mut c_char,
    cap: usize,
) -> usize {
    if ctrl.is_null() {
        return 0;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `ctrl` is an active `Rc<VmControl>` pointer owned by Lua's
        // registry userdata until `__gc` runs on `lua_close`.
        let control = unsafe { &*(ctrl as *const VmControl) };
        match control.stopped_message() {
            Some(msg) => unsafe { write_to_c_buf(&msg, buf, cap) },
            None => 0,
        }
    }));
    result.unwrap_or(0)
}

/// Releases the `Rc<VmControl>` reference owned by Lua's registry userdata on `lua_close`.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
pub extern "C" fn weavon_ctrl_drop_rs(ctrl: *mut c_void) {
    if ctrl.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `ctrl` was produced by `Rc::into_raw` in `install_control` and
        // `weavon_ctrl_gc` nulls the slot before calling this function once.
        unsafe {
            drop(Rc::from_raw(ctrl as *const VmControl));
        }
    }));
}

/// Installs `control` in `lua`'s registry so instrumented C loops in Lua and LPeg
/// can poll deadlines, cancellation tokens, and instruction budgets.
#[allow(unsafe_code)]
pub(crate) fn install_control(lua: &Lua, control: Rc<VmControl>) -> mlua::Result<()> {
    let install = bridge_fn(lua, ffi::weavon_install_ctrl)?;
    let raw = Rc::into_raw(control) as *mut c_void;
    if let Err(err) = install.call::<()>(Value::LightUserData(LightUserData(raw))) {
        // SAFETY: `weavon_install_ctrl` only writes `raw` into the GC-managed
        // userdata after all fallible Lua operations succeed, so an `Err` means
        // Lua never took ownership of `raw`.
        unsafe {
            drop(Rc::from_raw(raw as *const VmControl));
        }
        return Err(err);
    }
    Ok(())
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
