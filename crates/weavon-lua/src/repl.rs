//! The process parts of `pandoc.cli.repl`: the banner and the check for a
//! terminal. The loop itself is Lua code in `cli.lua`.
//!
//! Pandoc writes the banner through its buffered standard output handle.
//! On a terminal the banner comes first. On a pipe or a file it comes at
//! the end of the run, after the text of Lua `print`, which flushes each
//! line (oracle: `printf '1\n' | pandoc lua -e 'pandoc.cli.repl()'`). So
//! the banner waits in the state until the state closes when standard
//! output is not a terminal.

use std::io::{IsTerminal, Write};

use mlua::{Lua, Table};

/// The banner of the standard Lua interpreter (`LUA_COPYRIGHT` of the
/// Lua 5.4.8 sources), which Pandoc 3.13 writes at the start of a REPL.
pub(crate) const BANNER: &str = "Lua 5.4.8  Copyright (C) 1994-2025 Lua.org, PUC-Rio\n";

/// Bytes for standard output that wait until the Lua state closes.
#[derive(Debug, Default)]
pub(crate) struct DeferredStdout(pub(crate) Vec<u8>);

impl Drop for DeferredStdout {
    fn drop(&mut self) {
        if self.0.is_empty() {
            return;
        }
        let mut stdout = std::io::stdout().lock();
        // The state closes after the script, so no caller gets an error.
        let _ = stdout.write_all(&self.0);
        let _ = stdout.flush();
    }
}

/// Adds the Rust functions of the REPL to the table of the prelude.
pub(crate) fn install(lua: &Lua, native: &Table) -> mlua::Result<()> {
    crate::push::set_value(
        native,
        "repl_terminal",
        mlua::Value::Function(lua.create_function(|_, ()| {
            Ok(std::io::stdin().is_terminal() && std::io::stdout().is_terminal())
        })?),
    )?;
    crate::push::set_value(
        native,
        "repl_banner",
        mlua::Value::Function(lua.create_function(|lua, ()| {
            banner(lua, std::io::stdout().is_terminal());
            Ok(())
        })?),
    )?;
    Ok(())
}

/// Writes the banner now on a terminal, or keeps it until the state closes.
pub(crate) fn banner(lua: &Lua, terminal: bool) {
    if terminal {
        let mut stdout = std::io::stdout().lock();
        let _ = stdout.write_all(BANNER.as_bytes());
        let _ = stdout.flush();
        return;
    }
    if let Some(mut deferred) = lua.app_data_mut::<DeferredStdout>() {
        deferred.0.extend_from_slice(BANNER.as_bytes());
        return;
    }
    lua.set_app_data(DeferredStdout(BANNER.as_bytes().to_vec()));
}
