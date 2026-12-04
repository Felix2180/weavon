//! The Lua state of Weavon and its two modes.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use mlua::{HookTriggers, Lua, LuaOptions, StdLib, VmState};
use weavon_core::{CancelToken, Error};

/// How much of the Lua standard library a script gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The libraries of Pandoc 3.13: `io`, `os`, `debug` and `package` with
    /// `package.loadlib`. A script has the access of the program itself, as
    /// in Pandoc, also when Pandoc runs with `--sandbox`. This mode is not a
    /// security boundary.
    Full,
    /// For a server that runs scripts from the network: no `io`, `os`,
    /// `debug` or `package`, no `dofile`, `loadfile` or `string.dump`, and
    /// `load` accepts only text.
    Restricted,
    /// For scripts that are not trusted but need files (ADR 30): the
    /// libraries of restricted mode, and `io`, `os`, `package`, `require`,
    /// `loadfile` and `dofile` as Lua code that uses the [`Host`] of the
    /// conversion for each file, the environment and the clock. The host
    /// is the security boundary, for example a
    /// [`PolicyHost`](weavon_core::PolicyHost). There is no `debug`,
    /// `package.loadlib`, `io.popen`, `os.execute`, `os.exit` or binary
    /// chunk. The system functions of `pandoc.system` are those of
    /// restricted mode; the readers, the writers and `pandoc.mediabag` use
    /// the host of the conversion.
    ///
    /// [`Host`]: weavon_core::Host
    Sandboxed,
}

/// The resource limits of a Lua state.
///
/// Pandoc has no such limits. A limit of `None` means "no limit". The
/// memory limit counts the memory of the Lua state. It does not count the
/// copies of document values that Rust holds for the objects of a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeLimits {
    /// The largest number of Lua VM instructions that the state can run.
    ///
    /// The count has a resolution of 1000 instructions. One call of a C
    /// function, for example a pattern match of `string.find`, is one
    /// instruction, however long it runs.
    pub max_instructions: Option<u64>,
    /// The largest number of bytes that the state can allocate.
    pub max_memory: Option<usize>,
}

impl RuntimeLimits {
    /// Returns the default limits of a mode.
    ///
    /// Pandoc has no limit. The limits of full mode are values that an
    /// ordinary filter does not reach: 100,000 million instructions and
    /// 1 GiB of memory. Restricted and sandboxed mode permit 500 million
    /// instructions and 256 MiB of memory.
    pub fn for_mode(mode: Mode) -> Self {
        match mode {
            Mode::Full => RuntimeLimits {
                max_instructions: Some(100_000_000_000),
                max_memory: Some(1 << 30),
            },
            Mode::Restricted | Mode::Sandboxed => RuntimeLimits {
                max_instructions: Some(500_000_000),
                max_memory: Some(256 << 20),
            },
        }
    }
}

/// The number of VM instructions between two checks of the budget.
const HOOK_INTERVAL: u32 = 1000;

/// The message of the error that stops a script at the instruction limit.
pub const INSTRUCTION_LIMIT_MESSAGE: &str = "the script reached the Lua instruction limit";

/// The error when a Lua pattern can exceed the work limit.
pub const PATTERN_LIMIT_MESSAGE: &str = "the Lua string pattern exceeds the work limit";

/// The message of the error that stops a script at the conversion deadline.
pub const DEADLINE_MESSAGE: &str = "The conversion deadline passed.";

/// The message of the error that stops a script after a cancellation.
pub const CANCELLED_MESSAGE: &str = "The conversion was cancelled.";

/// What stops a running script from outside the state.
#[derive(Debug, Clone)]
struct Interrupt {
    deadline: Option<Instant>,
    cancel: Option<CancelToken>,
}

impl Interrupt {
    /// Returns the message of the stop, if the script must stop now.
    fn message(&self) -> Option<&'static str> {
        if self.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
            Some(CANCELLED_MESSAGE)
        } else if self
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            Some(DEADLINE_MESSAGE)
        } else {
            None
        }
    }
}

/// Removes what restricted mode must not have and that `Lua::new_with`
/// always loads with the base library.
const RESTRICT: &str = r#"
dofile = nil
loadfile = nil
string.dump = nil
local load_any_mode = load
local type, find, sub, select = type, string.find, string.sub, select
local match, gmatch, gsub = string.match, string.gmatch, string.gsub
local byte, error, tostring = string.byte, error, tostring
local pattern_error = ...

local function string_length(value)
  if type(value) == 'string' then return #value end
  if type(value) == 'number' then return #tostring(value) end
  return 0
end

-- Lua cannot run the instruction hook inside its matcher. Bound the number
-- of starting positions and the choices the matcher can try at each one.
local function check_pattern(subject, pattern, can_anchor)
  local length, size = string_length(subject), string_length(pattern)
  if size > 256 or length > 65536 then error(pattern_error, 3) end
  if type(pattern) ~= 'string' then return end
  local positions = length + 1
  local anchored = can_anchor and byte(pattern, 1) == 94 -- ^
  local base = (size + 1) * (anchored and 1 or positions)
  local work, repeats, i = base, 0, anchored and 2 or 1
  while i <= size do
    local token = byte(pattern, i)
    if token == 37 then -- %
      local escape = byte(pattern, i + 1)
      if escape == 98 then -- %b reads two delimiters and can scan the subject.
        repeats = repeats + 1
        work, i = work * positions, i + 3
      elseif escape and escape >= 48 and escape <= 57 then -- Backreference.
        repeats = repeats + 1
        work, i = work * positions, i + 1
      elseif escape == 102 and byte(pattern, i + 2) == 91 then -- %f[set]
        i = i + 1
      else
        i = i + 1
      end
    elseif token == 91 then -- Character class.
      local start = i
      i = i + (byte(pattern, i + 1) == 94 and 2 or 1)
      repeat
        i = i + (byte(pattern, i) == 37 and 2 or 1)
      until i > size or byte(pattern, i) == 93
      -- A greedy repeat on a single negated literal `[^X]+X` or `[^X]*X`
      -- stops at the first `X` and cannot backtrack.
      local next_op = byte(pattern, i + 1)
      if (next_op == 42 or next_op == 43) and i == start + 3
        and byte(pattern, start + 1) == 94 and byte(pattern, start + 2) ~= 37
        and byte(pattern, i + 2) == byte(pattern, start + 2) then
        i = i + 1
      end
    elseif token == 63 then -- ?
      work = work * 2
    elseif token == 42 or token == 43 or token == 45 then -- *, +, -
      -- A final repeat (or one followed only by `$`) scans its run only on
      -- success. There is no suffix that can fail and make Lua backtrack.
      if i < size and not (i + 1 == size and byte(pattern, size) == 36) then
        repeats = repeats + 1
        work = work * positions
      end
    end
    if (repeats >= 2 and work > 4194304) or (repeats == 1 and length > 32768) or (repeats == 0 and work > 4194304) then
      error(pattern_error, 3)
    end
    i = i + 1
  end
end

string.find = function(subject, pattern, init, plain)
  if not plain then check_pattern(subject, pattern, true) end
  return find(subject, pattern, init, plain)
end
string.match = function(subject, pattern, ...)
  check_pattern(subject, pattern, true)
  return match(subject, pattern, ...)
end
string.gmatch = function(subject, pattern, ...)
  check_pattern(subject, pattern, false)
  return gmatch(subject, pattern, ...)
end
string.gsub = function(subject, pattern, ...)
  check_pattern(subject, pattern, true)
  return gsub(subject, pattern, ...)
end

load = function(chunk, chunkname, mode, ...)
  local text_mode = 't'
  if type(mode) == 'string' and not find(mode, 't', 1, true) then
    if type(chunk) ~= 'string' then
      text_mode = ''
    elseif sub(chunk, 1, 1) ~= '\27' then
      return nil, "attempt to load a text chunk (mode is '" .. mode .. "')"
    end
  end
  if select('#', ...) == 0 then
    return load_any_mode(chunk, chunkname, text_mode)
  end
  return load_any_mode(chunk, chunkname, text_mode, ...)
end
"#;

/// The message of the error when a script of restricted or sandboxed mode
/// gives a table a metatable with a `__gc` field.
pub const FINALIZER_MESSAGE: &str =
    "a __gc metamethod is not permitted in restricted and sandboxed mode";

/// Refuses each metatable with a `__gc` field in restricted and sandboxed
/// mode. Lua 5.4 runs no hook during a finalizer (`lgc.c`, `GCTM`), so the
/// instruction limit and the deadline cannot stop an endless `__gc`
/// function. Lua marks a table for finalization only when `setmetatable`
/// sees a `__gc` field, so a field that a script adds later has no effect.
/// The metatables of the prelude get the same check in `push::metatable`.
const NO_FINALIZERS: &str = r#"
local setmetatable, rawget, type, error, message = setmetatable, rawget, type, error, ...
_G.setmetatable = function(value, metatable)
  if type(metatable) == 'table' and rawget(metatable, '__gc') ~= nil then
    error(message, 2)
  end
  return setmetatable(value, metatable)
end
"#;

/// The marker of a state that refuses `__gc` metamethods.
#[derive(Debug, Clone, Copy)]
pub(crate) struct NoFinalizers;

/// Returns an error when `metatable` has a `__gc` field and the state
/// refuses `__gc` metamethods.
pub(crate) fn check_finalizer(lua: &Lua, metatable: &mlua::Table) -> mlua::Result<()> {
    if lua.app_data_ref::<NoFinalizers>().is_some()
        && !matches!(metatable.raw_get::<mlua::Value>("__gc")?, mlua::Value::Nil)
    {
        return Err(mlua::Error::runtime(FINALIZER_MESSAGE));
    }
    Ok(())
}

/// Sets the character locale of the process (`LC_CTYPE`) from the
/// environment, one time, before the first state of full mode exists.
/// Pandoc runs Lua in that locale, so the character classes,
/// `string.upper`, `string.lower` and `%q` agree with Pandoc for bytes from
/// 128 (row I-LUA-13). The other categories stay `C`, so the number format
/// of Lua does not change. The Rust code of Weavon does not read the C
/// locale.
fn use_environment_locale() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // A failure keeps the C locale, as a program without the call has.
        if let Ok(lua) = Lua::new_with(StdLib::OS, LuaOptions::default()) {
            let _ = lua.load("os.setlocale('', 'ctype')").exec();
        }
    });
}

/// One Lua 5.4.8 state.
///
/// The first state of full mode in a process sets the character locale of
/// the whole process (`LC_CTYPE`) from the environment, as Pandoc runs Lua
/// in that locale. A program that embeds the crate gets that change.
/// Restricted mode does not change the locale of the process, because
/// `setlocale` is not safe while other threads of a server run C code.
pub struct LuaRuntime {
    lua: Lua,
    mode: Mode,
    /// `true` when the state has the hook that counts instructions and
    /// checks the interrupt.
    hooked: Cell<bool>,
}

impl LuaRuntime {
    /// Makes a Lua state with the libraries and the limits of `mode`.
    pub fn new(mode: Mode) -> Result<Self, Error> {
        Self::with_limits(mode, RuntimeLimits::for_mode(mode))
    }

    /// Makes a Lua state with the libraries of `mode` and the given limits.
    pub fn with_limits(mode: Mode, limits: RuntimeLimits) -> Result<Self, Error> {
        if mode == Mode::Full {
            use_environment_locale();
        }
        let lua = match mode {
            Mode::Full => full_state(),
            Mode::Restricted | Mode::Sandboxed => {
                let libs = StdLib::COROUTINE
                    | StdLib::TABLE
                    | StdLib::STRING
                    | StdLib::UTF8
                    | StdLib::MATH;
                Lua::new_with(libs, LuaOptions::default()).map_err(|e| to_error(&e))?
            }
        };
        if mode != Mode::Full {
            lua.load(RESTRICT)
                .set_name("=weavon setup")
                .call::<()>(PATTERN_LIMIT_MESSAGE)
                .map_err(|e| to_error(&e))?;
        }
        if mode == Mode::Sandboxed {
            crate::sandbox::install(&lua).map_err(|e| to_error(&e))?;
        }
        if mode != Mode::Full {
            lua.load(NO_FINALIZERS)
                .set_name("=weavon finalizers")
                .call::<()>(FINALIZER_MESSAGE)
                .map_err(|e| to_error(&e))?;
            lua.set_app_data(NoFinalizers);
        }
        lua.set_app_data(limits);
        crate::lpeg::install(&lua, mode).map_err(|e| to_error(&e))?;
        if let Some(bytes) = limits.max_memory {
            lua.set_memory_limit(bytes).map_err(|e| to_error(&e))?;
        }
        if let Some(budget) = limits.max_instructions {
            set_instruction_limit(&lua, Some(budget)).map_err(|e| to_error(&e))?;
        }
        Ok(LuaRuntime {
            lua,
            mode,
            hooked: Cell::new(limits.max_instructions.is_some()),
        })
    }

    /// Stops each running script of the state when `deadline` passes or
    /// when `cancel` is cancelled, also inside an endless loop. The state
    /// checks both each 1000 VM instructions. The error has the message
    /// [`DEADLINE_MESSAGE`] or [`CANCELLED_MESSAGE`]. `None` and `None`
    /// remove the check.
    ///
    /// The check runs between VM instructions only. One C call, such as a
    /// `string.find` pattern with much backtracking, is one instruction, so
    /// the check cannot stop it in the middle. After the check stops a
    /// script, each next instruction of the state fails. So do not use the
    /// state again after a stop.
    pub fn set_interrupt(
        &self,
        deadline: Option<Instant>,
        cancel: Option<CancelToken>,
    ) -> Result<(), Error> {
        if deadline.is_none() && cancel.is_none() {
            self.lua.remove_app_data::<Interrupt>();
            return Ok(());
        }
        self.lua.set_app_data(Interrupt { deadline, cancel });
        if !self.hooked.get() {
            set_instruction_limit(&self.lua, None).map_err(|e| to_error(&e))?;
            self.hooked.set(true);
        }
        Ok(())
    }

    /// Returns the mode of the state.
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Returns the `mlua` handle of the state.
    pub fn lua(&self) -> &Lua {
        &self.lua
    }

    /// Runs a chunk of Lua text. `name` is the chunk name that Lua shows in
    /// its messages, for example `@filter.lua`.
    /// In restricted and sandboxed mode the chunk must be text: Lua does not check
    /// binary chunks, and a crafted one can read and write memory.
    pub fn run(&self, name: &str, source: &[u8]) -> Result<(), Error> {
        load_code(&self.lua, self.mode, source)
            .set_name(name)
            .exec()
            .map_err(|e| to_error(&e))
    }
}

/// Prepares a chunk of code from outside the crate. Restricted and
/// sandboxed mode accept only text, full mode also a binary chunk, as
/// Pandoc does.
pub(crate) fn load_code<'a>(lua: &'a Lua, mode: Mode, source: &'a [u8]) -> mlua::chunk::Chunk<'a> {
    let chunk = lua.load(source);
    match mode {
        Mode::Full => chunk,
        Mode::Restricted | Mode::Sandboxed => chunk.set_mode(mlua::chunk::ChunkMode::Text),
    }
}

/// Makes the state of full mode.
///
/// This function holds the first `unsafe` call of the crate (ADR 11); the
/// second is in `lpeg.rs` (ADR 19).
#[allow(unsafe_code)]
fn full_state() -> Lua {
    // SAFETY: `Lua::unsafe_new_with` is `unsafe` because the libraries
    // `debug` and `package` let Lua code break the invariants of `mlua`:
    // `debug` can change the metatable of a userdata value, and
    // `package.loadlib` loads C code. Pandoc gives each filter these
    // libraries, and `Lua::new_with` refuses them, so no safe call gives
    // the state of Pandoc. The argument for this call has three parts.
    // 1. The Lua code of full mode is a script that the user of the
    //    program names on the command line. It has the trust of the
    //    program, as a filter of Pandoc has. A document is data: no
    //    function of this crate runs text of a document as Lua code.
    // 2. A caller that runs scripts from another source must use
    //    `Mode::Restricted`, which calls the safe `Lua::new_with`.
    // 3. The call itself has no precondition on its arguments. The values
    //    `StdLib::ALL` and `LuaOptions::default()` are constants.
    unsafe { Lua::unsafe_new_with(StdLib::ALL, LuaOptions::default()) }
}

/// Stops the state after `budget` VM instructions (`None`: no budget), or
/// at the interrupt of [`LuaRuntime::set_interrupt`].
///
/// A hook that returns an error one time is not sufficient: `pcall` catches
/// the error, and the loop continues until the next hook call. So when the
/// script must stop, the callback gives the current thread a hook that
/// fails at each instruction. A thread that was created earlier still has
/// the counting hook, which does the same within `HOOK_INTERVAL`
/// instructions.
fn set_instruction_limit(lua: &Lua, budget: Option<u64>) -> mlua::Result<()> {
    let remaining = Rc::new(Cell::new(budget));
    lua.set_global_hook(
        HookTriggers::new().every_nth_instruction(HOOK_INTERVAL),
        move |lua, _debug| {
            let interrupted = lua
                .app_data_ref::<Interrupt>()
                .and_then(|interrupt| interrupt.message());
            if let Some(message) = interrupted {
                return stop(lua, message);
            }
            if let Some(left) = remaining.get() {
                let left = left.saturating_sub(u64::from(HOOK_INTERVAL));
                remaining.set(Some(left));
                if left == 0 {
                    return stop(lua, INSTRUCTION_LIMIT_MESSAGE);
                }
            }
            Ok(VmState::Continue)
        },
    )
}

/// Makes each next instruction of the current thread fail with `message`.
fn stop(lua: &Lua, message: &'static str) -> mlua::Result<VmState> {
    lua.current_thread().set_hook(
        HookTriggers::new().every_nth_instruction(1),
        move |_lua, _debug| Err(mlua::Error::runtime(message)),
    )?;
    Err(mlua::Error::runtime(message))
}

/// Returns the message of a Lua error as the Lua interpreter gives it,
/// without the prefix that `mlua` adds for the error kind.
pub(crate) fn message(error: &mlua::Error) -> String {
    match error {
        mlua::Error::RuntimeError(text) | mlua::Error::MemoryError(text) => text.clone(),
        mlua::Error::SyntaxError { message, .. } => message.clone(),
        mlua::Error::CallbackError { cause, .. } => message(cause),
        mlua::Error::WithContext { cause, .. } => message(cause),
        other => other.to_string(),
    }
}

/// Converts an `mlua` error to the error of a Lua script.
pub(crate) fn to_error(error: &mlua::Error) -> Error {
    Error::Lua(weavon_ast::Text::from(message(error)))
}
