//! The Lua libraries `io`, `os` and `package` of sandboxed mode (ADR 30).
//!
//! The libraries are Lua code over the operations of `vfs.rs`, which call
//! the host of the conversion. A file is a Lua table: a read loads the
//! whole file through the host, and a write keeps the bytes in the state
//! until `flush`, `close`, the end of the conversion or the garbage
//! collector. The memory limit of the state counts the bytes. `require`
//! searches `package.path` through the host. There is no `debug`,
//! `package.loadlib`, `io.popen`, `os.execute`, `os.exit` or binary chunk.

use mlua::{Function, Lua, Table, Value};

/// The registry key of the control table of the sandbox libraries.
const CONTROL: &str = "weavon.sandbox";

/// Gives the state of sandboxed mode its libraries `io`, `os` and
/// `package`, and `require`, `loadfile` and `dofile`.
/// Returns the metatable of the files of the sandbox, which has a
/// finalizer that writes a file that a script did not close.
pub(crate) fn install(lua: &Lua) -> mlua::Result<Table> {
    let (control, file_metatable): (Table, Table) = lua
        .load(crate::chunks::sandbox())
        .set_name("=weavon sandbox")
        .call(())?;
    lua.set_named_registry_value(CONTROL, control)?;
    Ok(file_metatable)
}

/// Sets the operation function of the current conversion, or removes it.
pub(crate) fn activate(lua: &Lua, op: Option<Function>) -> mlua::Result<()> {
    let control: Table = lua.named_registry_value(CONTROL)?;
    let value = op.map_or(Value::Nil, Value::Function);
    control.get::<Function>("install")?.call::<()>(value)
}

/// Flushes and closes each open file of the scripts, while the operation
/// function of the conversion still works.
pub(crate) fn close_all(lua: &Lua) -> mlua::Result<()> {
    let control: Table = lua.named_registry_value(CONTROL)?;
    control.get::<Function>("close_all")?.call::<()>(())
}
