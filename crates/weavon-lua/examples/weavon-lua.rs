//! A small driver for the crate, for tests against the oracle.
//!
//! - `weavon-lua lua FILE` runs a Lua file in full mode.
//! - `weavon-lua restricted FILE` and `weavon-lua sandboxed FILE` run a Lua
//!   file in restricted mode and in sandboxed mode.
//! - `weavon-lua filter FILE [FORMAT]` reads a document in the JSON form
//!   from standard input, applies the Lua filter `FILE`, and writes the
//!   result as `pandoc -f json -t json --lua-filter FILE` does.
//! - `weavon-lua pool FILE JSON...` applies the Lua filter `FILE` to each
//!   document in the JSON form, one after the other, with the pool of Lua
//!   states on, as `weavon build` does. It writes the pool counts last.

use std::io::{Read, Write};
use std::process::ExitCode;

use weavon_ast::json;
use weavon_core::{Context, Error};
use weavon_lua::{FilterEnvironment, LuaFilter, LuaRuntime, Mode, apply_filter};

fn run(args: &[String]) -> Result<(), Error> {
    let read =
        |file: &String| std::fs::read(file).map_err(|e| Error::Io(format!("{file}: {e}").into()));
    match args {
        [command, file] if ["lua", "restricted", "sandboxed"].contains(&command.as_str()) => {
            let mode = match command.as_str() {
                "lua" => Mode::Full,
                "restricted" => Mode::Restricted,
                _ => Mode::Sandboxed,
            };
            LuaRuntime::new(mode)?.run(&format!("@{file}"), &read(file)?)
        }
        [command, file, rest @ ..] if command == "filter" => {
            let source = read(file)?;
            let mut input = String::new();
            std::io::stdin()
                .read_to_string(&mut input)
                .map_err(|e| Error::Io(e.to_string().into()))?;
            let mut doc =
                json::from_json(&input).map_err(|e| Error::Parse(e.to_string().into()))?;
            let format = rest.first().map_or("json", String::as_str);
            let filter = LuaFilter {
                path: file,
                source: &source,
            };
            let mut context = Context::native();
            let mut environment = FilterEnvironment::new(format);
            environment.readers = weavon::formats::reader;
            environment.writers = weavon::formats::writer;
            apply_filter(&mut doc, &filter, &environment, &mut context)?;
            let mut text = json::to_json(&doc);
            text.push('\n');
            std::io::stdout()
                .write_all(text.as_bytes())
                .map_err(|e| Error::Io(e.to_string().into()))
        }
        [command, file, inputs @ ..] if command == "pool" => {
            let source = read(file)?;
            let filter = LuaFilter {
                path: file,
                source: &source,
            };
            let environment = FilterEnvironment::new("json");
            let _pool = weavon_lua::enable_thread_pool();
            for input in inputs {
                let text = String::from_utf8_lossy(&read(input)?).into_owned();
                let mut doc =
                    json::from_json(&text).map_err(|e| Error::Parse(e.to_string().into()))?;
                apply_filter(&mut doc, &filter, &environment, &mut Context::native())?;
            }
            println!("{:?}", weavon_lua::pool_stats());
            Ok(())
        }
        _ => Err(Error::Option(
            "usage: weavon-lua lua|restricted|sandboxed FILE, weavon-lua filter FILE [FORMAT], \
             or weavon-lua pool FILE JSON..."
                .into(),
        )),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(1))
        }
    }
}
