//! The processor time of the process from the C function `clock`.

use std::cell::OnceCell;
use std::time::Duration;

use mlua::{Function, Lua, LuaOptions, StdLib};

thread_local! {
    /// A small Lua state with the `os` library: its `os.clock` calls the C
    /// function `clock`. Scripts never see this state.
    static CLOCK: OnceCell<Option<(Lua, Function)>> = const { OnceCell::new() };
}

/// Returns the processor time that the process used, from the C function
/// `clock` of the Lua `os` library. The safe standard library of Rust has no
/// processor clock. `None` when `clock` fails.
pub(crate) fn processor_time() -> Option<Duration> {
    CLOCK.with(|cell| {
        let (_, clock) = cell
            .get_or_init(|| {
                let lua = Lua::new_with(StdLib::OS, LuaOptions::default()).ok()?;
                let os = crate::push::get_table(&lua.globals(), "os").ok()?;
                let clock = crate::push::get_function(&os, "clock").ok()?;
                Some((lua, clock))
            })
            .as_ref()?;
        let seconds = match clock.call::<mlua::Value>(mlua::Value::Nil).ok()? {
            mlua::Value::Number(n) => n,
            mlua::Value::Integer(n) => n as f64,
            _ => return None,
        };
        Duration::try_from_secs_f64(seconds).ok()
    })
}

/// Returns the processor time of `host`, or the time of [`processor_time`]
/// when the host has no processor clock, as a positive number of
/// picoseconds. Pandoc gives `getCPUTime` in picoseconds.
pub(crate) fn picoseconds(host: &mut dyn weavon_core::Host) -> std::io::Result<i64> {
    let time = match host.processor_time() {
        Ok(time) => time,
        Err(error) => processor_time().ok_or(error)?,
    };
    let picoseconds = i64::try_from(time.as_nanos().saturating_mul(1000)).unwrap_or(i64::MAX);
    Ok(picoseconds.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_c_clock_gives_a_time_that_does_not_decrease() {
        let first = processor_time().unwrap_or_default();
        let mut spin = 0u64;
        for index in 0..3_000_000u64 {
            spin = spin.wrapping_mul(31).wrapping_add(index);
        }
        std::hint::black_box(spin);
        let second = processor_time().unwrap_or_default();
        assert!(second >= first);
        assert!(second > Duration::ZERO);
        let mut pure = weavon_core::PureHost::default();
        assert!(picoseconds(&mut pure).unwrap_or_default() > 0);
    }
}
