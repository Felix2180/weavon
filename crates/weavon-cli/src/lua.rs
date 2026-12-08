//! Lua scripts: filters (`--lua-filter`, `-L` and a Lua item of
//! `filters:`), custom readers (`-f FILE.lua`), custom writers
//! (`-t FILE.lua`) and the interpreter (`pandoc lua`).
//!
//! A script file is found and read with the file system of the process,
//! also under `--sandbox`, because Pandoc runs Lua scripts outside the
//! sandbox (ADR 11).

use weavon::ast::Pandoc;
use weavon::{Context, Output, ReaderOptions, Result, WriterOptions};
#[cfg(feature = "lua")]
use weavon::{Host, LogMessage, NativeHost};

#[cfg(feature = "lua")]
use crate::convert::data_file;
use crate::settings::Settings;

/// The file that Pandoc runs for the Lua filter `path`: the path itself,
/// else `filters/PATH` of the user data folder or `PANDOC_DATA_DIRS`. When
/// none exists, the path stays, so that the error names it.
#[cfg(feature = "lua")]
fn find(path: &str, data_dir: &str, extra_data_dirs: &[weavon::Text]) -> String {
    if NativeHost.file_exists(path) {
        return path.to_owned();
    }
    for dir in std::iter::once(data_dir).chain(extra_data_dirs.iter().map(weavon::Text::as_str)) {
        let candidate = data_file(dir, "filters", path);
        if NativeHost.file_exists(&candidate) {
            return candidate;
        }
    }
    path.to_owned()
}

/// The request headers that a filter sees: the first value of each header
/// name of the command line, then the default `User-Agent` when the command
/// line has no header of that exact name. Names are compared with their case.
#[cfg(feature = "lua")]
fn request_headers(settings: &Settings) -> Vec<(weavon::ast::Text, weavon::ast::Text)> {
    let mut seen = std::collections::HashSet::new();
    let mut headers: Vec<(weavon::ast::Text, weavon::ast::Text)> = settings
        .request_headers
        .iter()
        .filter(|(name, _)| seen.insert(name.as_str()))
        .map(|(name, value)| (name.as_str().into(), value.as_str().into()))
        .collect();
    if !seen.contains("User-Agent") {
        headers.push((
            "User-Agent".into(),
            weavon_data::concat2("pandoc/", weavon::PANDOC_VERSION).into(),
        ));
    }
    headers
}

/// The options of the conversion that a Lua filter sees as
/// `PANDOC_READER_OPTIONS` and `PANDOC_WRITER_OPTIONS`.
#[derive(Clone, Copy)]
#[cfg_attr(
    not(feature = "lua"),
    expect(dead_code, reason = "without Lua no script reads the options")
)]
pub struct Options<'a> {
    /// The options of the reader.
    pub reader: &'a ReaderOptions,
    /// The options of the writer, with the template and the variables.
    pub writer: &'a WriterOptions,
}

/// The environment of a Lua script: the state of the conversion as the
/// globals `PANDOC_STATE`, `PANDOC_READER_OPTIONS` and
/// `PANDOC_WRITER_OPTIONS` show it, and the registry of formats for
/// `pandoc.read` and `pandoc.write`.
#[cfg(feature = "lua")]
fn environment(
    format: &str,
    settings: &Settings,
    data_dir: &str,
    options: Options<'_>,
    context: &Context,
) -> weavon_lua::FilterEnvironment {
    let mut environment = weavon_lua::FilterEnvironment::new(format);
    environment.readers = weavon::formats::reader;
    environment.writers = weavon::formats::writer;
    environment.citeproc = Some(|context, doc, environment| {
        crate::convert::run_lua_citeproc(context, doc, environment)
    });
    environment.references = Some(|context, doc, environment| {
        crate::convert::with_lua_citation_hooks(context, environment, |context, mut hooks| {
            weavon_citeproc::filter::collect_references(context, doc, &mut hooks)
        })
    });
    environment.json_filter = Some(|context, doc, path, args, environment| {
        let data_dir = context.state.user_data_dir.clone().unwrap_or_default();
        let saved = (environment.sandbox && environment.mode == weavon_lua::Mode::Full)
            .then(|| context.replace_host(Box::new(NativeHost)));
        let result = crate::filter::run(
            path,
            doc,
            args,
            &data_dir,
            &environment.reader_options,
            crate::filter::current_lua_api_version(),
            context,
        );
        if let Some(host) = saved {
            context.replace_host(host);
        }
        result
    });
    environment.sandbox = settings.sandbox;
    if settings.native.mode.is_native() && settings.sandbox {
        environment.mode = weavon_lua::Mode::Sandboxed;
        environment.limits = weavon_lua::RuntimeLimits::for_mode(weavon_lua::Mode::Sandboxed);
    }
    // Standard input is the input file `-`.
    environment.input_files = if context.state.input_files.is_empty() {
        vec!["-".into()]
    } else {
        context.state.input_files.clone()
    };
    environment.output_file = settings.output_file.as_deref().map(Into::into);
    environment.resource_path = settings
        .resource_path
        .iter()
        .map(|s| s.as_str().into())
        .collect();
    // A user data folder that the command line does not name counts only
    // when it exists.
    environment.user_data_dir = settings.data_dir.as_deref().map(Into::into).or_else(|| {
        matches!(
            NativeHost.path_kind(data_dir, true),
            Ok(weavon::PathKind::Directory)
        )
        .then(|| data_dir.into())
    });
    environment.request_headers = request_headers(settings);
    environment.trace = settings.trace;
    environment.verbosity = settings.verbosity.label().into();
    environment.reader_options = options.reader.clone();
    environment.writer_options = options.writer.clone();
    environment
}

/// Default wall-clock limit applied to each Lua script invocation in native
/// `--sandbox` mode when the caller did not set an outer deadline.
#[cfg(feature = "lua")]
const SANDBOX_LUA_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[cfg(feature = "lua")]
fn with_sandbox_deadline<T>(
    sandboxed: bool,
    context: &mut Context,
    body: impl FnOnce(&mut Context) -> T,
) -> T {
    let applied = sandboxed && context.deadline().is_none();
    if applied {
        context.set_deadline(Some(std::time::Instant::now() + SANDBOX_LUA_TIMEOUT));
    }
    let result = body(context);
    if applied {
        context.set_deadline(None);
    }
    result
}

/// Runs the Lua filter `path` on the document. `format` is the output
/// format without extensions, the value of `FORMAT`.
#[cfg(feature = "lua")]
pub fn run(
    path: &str,
    doc: &mut Pandoc,
    format: &str,
    settings: &Settings,
    data_dir: &str,
    options: Options<'_>,
    context: &mut Context,
) -> Result<()> {
    let label = find(path, data_dir, &context.state.data_dirs);
    crate::filter::report_progress(context, LogMessage::RunningFilter(label.as_str().into()));
    let started = std::time::Instant::now();
    let environment = environment(format, settings, data_dir, options, context);
    let sandboxed = environment.mode == weavon_lua::Mode::Sandboxed;
    let _api = crate::filter::scope_lua_api_version(settings.native.effective_filter_api());
    with_sandbox_deadline(sandboxed, context, |context| {
        weavon_lua::apply_filter_files(doc, &[label.as_str()], &environment, context)
    })?;
    let milliseconds = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    crate::filter::report_progress(
        context,
        LogMessage::FilterCompleted(label.into(), milliseconds),
    );
    Ok(())
}

/// `true` when a format name is a custom reader or writer script.
pub fn is_script(format: &str) -> bool {
    format.ends_with(".lua")
}

/// The script of a custom reader or writer: the path itself, else
/// `custom/PATH` of the user data folder or `PANDOC_DATA_DIRS`. When none
/// exists, the path stays, so that the error names it.
#[cfg(feature = "lua")]
fn find_custom(path: &str, data_dir: &str, extra_data_dirs: &[weavon::Text]) -> String {
    if NativeHost.file_exists(path) {
        return path.to_owned();
    }
    for dir in std::iter::once(data_dir).chain(extra_data_dirs.iter().map(weavon::Text::as_str)) {
        let candidate = data_file(dir, "custom", path);
        if NativeHost.file_exists(&candidate) {
            return candidate;
        }
    }
    path.to_owned()
}

/// The largest script file that the program reads: the input limit of the
/// conversion.
#[cfg(feature = "lua")]
fn max_script_bytes(context: &Context) -> usize {
    usize::try_from(context.limits.max_input_size).unwrap_or(usize::MAX)
}

/// A custom reader or writer script (`-f FILE.lua`, `-t FILE.lua`) with
/// its Lua state: the program uses one state for all calls, as Pandoc does.
#[cfg(feature = "lua")]
pub struct CustomScript {
    script: Box<weavon_lua::CustomScript>,
    filter_api: crate::native::FilterApiVersion,
    sandboxed: bool,
}

/// The kind of a custom reader or writer script.
#[cfg(feature = "lua")]
pub use weavon_lua::ScriptKind;

/// Loads the custom reader or writer script `path`: it runs the top-level
/// code one time.
#[cfg(feature = "lua")]
pub fn load_custom(
    path: &str,
    settings: &Settings,
    data_dir: &str,
    options: Options<'_>,
    context: &mut Context,
) -> Result<CustomScript> {
    let file = find_custom(path, data_dir, &context.state.data_dirs);
    let source = weavon_lua::read_script(&file, max_script_bytes(context))?;
    let script = weavon_lua::LuaFilter {
        path: &file,
        source: &source,
    };
    let environment = environment("", settings, data_dir, options, context);
    let sandboxed = environment.mode == weavon_lua::Mode::Sandboxed;
    let filter_api = settings.native.effective_filter_api();
    let _api = crate::filter::scope_lua_api_version(filter_api);
    with_sandbox_deadline(sandboxed, context, |context| {
        weavon_lua::CustomScript::load(&script, environment, context)
    })
    .map(|script| CustomScript {
        script: Box::new(script),
        filter_api,
        sandboxed,
    })
}

#[cfg(feature = "lua")]
impl CustomScript {
    /// The kind of the reader; an error when the script has no reader.
    pub fn reader_kind(&self) -> Result<ScriptKind> {
        self.script.reader_kind()
    }

    /// The kind of the writer; an error when the script has no writer.
    pub fn writer_kind(&self) -> Result<ScriptKind> {
        self.script.writer_kind()
    }

    /// The names that `opts.extensions` shows and the known extensions,
    /// for the extension changes of the format.
    pub fn extensions(
        &self,
        spec: &weavon::FormatSpec,
    ) -> Result<(Vec<weavon::ast::Text>, weavon::Extensions)> {
        self.script.extensions(&spec.changes, &spec.name)
    }

    /// The text of the global `Template`, or `None` without it.
    pub fn template(&mut self, context: &mut Context) -> Result<Option<String>> {
        let _api = crate::filter::scope_lua_api_version(self.filter_api);
        let sandboxed = self.sandboxed;
        with_sandbox_deadline(sandboxed, context, |context| {
            Ok(self
                .script
                .template(context)?
                .map(weavon::ast::Text::into_string))
        })
    }

    /// Reads text sources with `Reader`.
    pub fn read_text(
        &mut self,
        sources: &weavon::Sources,
        options: &ReaderOptions,
        extensions: &[weavon::ast::Text],
        context: &mut Context,
    ) -> Result<Pandoc> {
        let _api = crate::filter::scope_lua_api_version(self.filter_api);
        let sandboxed = self.sandboxed;
        with_sandbox_deadline(sandboxed, context, |context| {
            self.script.read_text(sources, options, extensions, context)
        })
    }

    /// Reads the bytes of one input with `ByteStringReader`.
    pub fn read_binary(
        &mut self,
        bytes: &[u8],
        options: &ReaderOptions,
        extensions: &[weavon::ast::Text],
        context: &mut Context,
    ) -> Result<Pandoc> {
        let _api = crate::filter::scope_lua_api_version(self.filter_api);
        let sandboxed = self.sandboxed;
        with_sandbox_deadline(sandboxed, context, |context| {
            self.script.read_binary(bytes, options, extensions, context)
        })
    }

    /// Writes the document with `Writer` or `ByteStringWriter`.
    pub fn write(
        &mut self,
        kind: ScriptKind,
        doc: &Pandoc,
        options: &WriterOptions,
        extensions: &[weavon::ast::Text],
        context: &mut Context,
    ) -> Result<Output> {
        let _api = crate::filter::scope_lua_api_version(self.filter_api);
        let sandboxed = self.sandboxed;
        with_sandbox_deadline(sandboxed, context, |context| {
            self.script.write(kind, doc, options, extensions, context)
        })
    }
}

/// Runs the Lua interpreter as `pandoc lua SCRIPT ARGS` does. `program` is
/// `pandoc lua`, or `pandoc-lua` for a program of that name. The script `-`,
/// and no script, read standard input, which error messages name `stdin`.
#[cfg(feature = "lua")]
pub fn interpreter(program: &str, options: &[String], args: &[String]) -> Result<()> {
    let mut context = Context::native();
    context.limits.max_nesting_depth = crate::CLI_MAX_NESTING_DEPTH;
    let max_bytes = max_script_bytes(&context);
    let script_argument = args.first().map(String::as_str);
    let (name, source) = match script_argument {
        Some(path) if path != "-" => (path.to_owned(), weavon_lua::read_script(path, max_bytes)?),
        _ => {
            let mut bytes = Vec::new();
            let limit = u64::try_from(max_bytes)
                .unwrap_or(u64::MAX)
                .saturating_add(1);
            std::io::Read::read_to_end(
                &mut std::io::Read::take(std::io::stdin(), limit),
                &mut bytes,
            )
            .map_err(|error| crate::io_err_fmt(format_args!("<stdin>: {error}")))?;
            if bytes.len() > max_bytes {
                return Err(weavon::Error::Lua(
                    format!("cannot read stdin: the file is larger than {max_bytes} bytes").into(),
                ));
            }
            ("stdin".to_owned(), bytes)
        }
    };
    let script = weavon_lua::LuaFilter {
        path: &name,
        source: &source,
    };
    let invocation = weavon_lua::Invocation {
        program,
        options,
        script: script_argument,
        arguments: args.get(1..).unwrap_or_default(),
    };
    let settings = Settings::default();
    let data_dir = crate::default_user_data_dir();
    context.state.user_data_dir = Some(data_dir.as_str().into());
    context.state.data_dirs = crate::pandoc_data_dirs()
        .into_iter()
        .map(Into::into)
        .collect();
    let reader = ReaderOptions::default();
    let writer = WriterOptions::default();
    let options = Options {
        reader: &reader,
        writer: &writer,
    };
    let environment = environment("", &settings, &data_dir, options, &context);
    weavon_lua::run_script(&script, &invocation, &environment, &mut context)
}

/// A program without the Cargo feature `lua` (for example a WebAssembly
/// build) gives the error of a Pandoc without Lua.
#[cfg(not(feature = "lua"))]
pub fn run(
    _path: &str,
    _doc: &mut Pandoc,
    _format: &str,
    _settings: &Settings,
    _data_dir: &str,
    _options: Options<'_>,
    _context: &mut Context,
) -> Result<()> {
    Err(weavon::Error::NoScriptingEngine)
}

/// Without Lua, a script has no kinds.
#[cfg(not(feature = "lua"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(dead_code, reason = "without Lua no script exists")]
pub enum ScriptKind {
    /// A text reader or writer.
    Text,
    /// A binary reader or writer.
    Binary,
}

/// Without Lua, no custom script can exist.
#[cfg(not(feature = "lua"))]
pub enum CustomScript {}

/// Without Lua, a custom reader or writer gives the error of a Pandoc
/// without Lua.
#[cfg(not(feature = "lua"))]
pub fn load_custom(
    _path: &str,
    _settings: &Settings,
    _data_dir: &str,
    _options: Options<'_>,
    _context: &mut Context,
) -> Result<CustomScript> {
    Err(weavon::Error::NoScriptingEngine)
}

#[cfg(not(feature = "lua"))]
impl CustomScript {
    /// No script exists without Lua.
    pub fn reader_kind(&self) -> Result<ScriptKind> {
        match *self {}
    }

    /// No script exists without Lua.
    pub fn writer_kind(&self) -> Result<ScriptKind> {
        match *self {}
    }

    /// No script exists without Lua.
    pub fn extensions(
        &self,
        _spec: &weavon::FormatSpec,
    ) -> Result<(Vec<weavon::ast::Text>, weavon::Extensions)> {
        match *self {}
    }

    /// No script exists without Lua.
    pub fn template(&mut self, _context: &mut Context) -> Result<Option<String>> {
        match *self {}
    }

    /// No script exists without Lua.
    pub fn read_text(
        &mut self,
        _sources: &weavon::Sources,
        _options: &ReaderOptions,
        _extensions: &[weavon::ast::Text],
        _context: &mut Context,
    ) -> Result<Pandoc> {
        match *self {}
    }

    /// No script exists without Lua.
    pub fn read_binary(
        &mut self,
        _bytes: &[u8],
        _options: &ReaderOptions,
        _extensions: &[weavon::ast::Text],
        _context: &mut Context,
    ) -> Result<Pandoc> {
        match *self {}
    }

    /// No script exists without Lua.
    pub fn write(
        &mut self,
        _kind: ScriptKind,
        _doc: &Pandoc,
        _options: &WriterOptions,
        _extensions: &[weavon::ast::Text],
        _context: &mut Context,
    ) -> Result<Output> {
        match *self {}
    }
}

/// Without Lua, `pandoc lua` gives the error of a Pandoc without Lua.
#[cfg(not(feature = "lua"))]
pub fn interpreter(_program: &str, _options: &[String], _args: &[String]) -> Result<()> {
    Err(weavon::Error::NoScriptingEngine)
}

#[cfg(all(test, feature = "lua"))]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_user_agent_replaces_the_default() {
        let mut settings = Settings {
            request_headers: vec![("A".to_owned(), "b".to_owned())],
            ..Settings::default()
        };
        assert_eq!(
            request_headers(&settings),
            [
                ("A".into(), "b".into()),
                ("User-Agent".into(), "pandoc/3.14".into())
            ]
        );
        settings.request_headers = vec![("User-Agent".to_owned(), "me".to_owned())];
        assert_eq!(
            request_headers(&settings),
            [("User-Agent".into(), "me".into())]
        );
    }

    /// <!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact --> for `--request-header` with `A:1 B:2 A:3 user-agent:x`:
    /// `A=1;B=2;user-agent=x;User-Agent=pandoc/3.14`.
    #[test]
    fn the_first_value_of_each_exact_name_stays() {
        let pairs = [("A", "1"), ("B", "2"), ("A", "3"), ("user-agent", "x")];
        let settings = Settings {
            request_headers: pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            ..Settings::default()
        };
        let text: Vec<String> = request_headers(&settings)
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        assert_eq!(
            text.join(";"),
            "A=1;B=2;user-agent=x;User-Agent=pandoc/3.14"
        );
    }
}
