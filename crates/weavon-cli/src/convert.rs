//! The conversion: read the inputs, call the reader, change the document,
//! call the writer and write the output.

mod input;
mod metadata;
pub(crate) mod native_steps;
#[cfg(test)]
mod resource_tests;
mod resources;
#[cfg(test)]
mod tests;

pub use crate::template::{TemplateCandidate, clean_template, template_candidates};
pub(crate) use input::{check_utf8, native_format_spec, read_stdin};
pub use input::{decode, expand_tabs, format_from_extension};
#[cfg(feature = "lua")]
pub(crate) use metadata::with_lua_citation_hooks;
pub use resources::{
    SandboxHost, check_highlight_style, data_file, data_path, print_highlight_style,
    resource_candidates,
};

use std::io::IsTerminal;
use std::path::Path;

use weavon::ast::{Block, Inline, MetaValue, Pandoc};
use weavon::error::io_error;
use weavon::{
    Context, Error, Extension, HighlightMethod, LogMessage, Output, ReaderOptions, Result,
    Verbosity, WrapOption, WriterOptions, formats,
};

use crate::lua::ScriptKind;
use crate::settings::{Eol, Filter, Settings};
use crate::subsystem;
use crate::subsystem::Subsystem;
use crate::template::{Includes, TemplateFiles, TemplateText, find_template};
use input::{
    InputReader, format_spec, guess_format, guess_output_format, input_files, read_inputs,
    reader_options,
};
use metadata::{
    Phase, add_citation_metadata, apply_metadata, document_language, load_translations,
    metadata_options, read_metadata_files, reader_language, run_citeproc,
};
use resources::{
    abbreviations, extract_media, load_highlight_theme, read_epub_metadata, read_include,
    read_sandbox_named_files, read_syntax_definitions,
};

/// Returns the error of Pandoc for a failed write of a file. The system
/// refuses to open a folder for a write, so GHC gives the system text
/// `Is a directory`; for a read, GHC gives its own text `is a directory`.
fn write_error(path: &str, operation: &str, error: &std::io::Error) -> Error {
    if error.kind() == std::io::ErrorKind::IsADirectory
        || (cfg!(windows) && Path::new(path).is_dir())
    {
        Error::Io(format!("{path}: {operation}: inappropriate type (Is a directory)").into())
    } else {
        io_error(path, operation, error)
    }
}

/// Removes each `SoftBreak` whose neighbours, as plain text, end and start
/// with an East Asian wide character (the extension
/// `east_asian_line_breaks`), in each list of inlines of the document.
fn remove_east_asian_line_breaks(doc: &mut Pandoc) {
    struct Breaks;
    impl weavon::ast::walk::VisitorMut for Breaks {
        fn inlines(&mut self, inlines: &mut Vec<Inline>) {
            let wide = |c: Option<char>| c.is_some_and(|c| weavon_layout::char_width(c) == 2);
            let text = |inline: &Inline| weavon::shared::stringify(std::slice::from_ref(inline));
            // A removal does not change the neighbours of another break, so
            // each break is judged on the list as the reader made it.
            let remove: Vec<bool> = (0..inlines.len())
                .map(|i| {
                    matches!(inlines[i], Inline::SoftBreak)
                        && i > 0
                        && inlines.get(i + 1).is_some_and(|next| {
                            wide(text(&inlines[i - 1]).chars().next_back())
                                && wide(text(next).chars().next())
                        })
                })
                .collect();
            let mut index = 0;
            inlines.retain(|_| {
                let keep = !remove[index];
                index += 1;
                keep
            });
        }
    }
    weavon::ast::walk::walk_mut(doc, &mut Breaks);
}

/// Changes the level of each heading. A heading below level 1 becomes a paragraph.
fn shift_headings(doc: &mut Pandoc, by: i64) {
    if by == 0 {
        return;
    }
    if let Some(title) = take_leading_title(&mut doc.blocks, by) {
        doc.meta.insert("title", title);
    }
    if let Some(Block::Div(b)) = doc.blocks.first_mut()
        && b.0.classes.first().is_some_and(|class| class == "section")
        && let Some(title) = take_leading_title(&mut b.1, by)
    {
        doc.meta.insert("title", title);
    }
    weavon::ast::walk::walk_blocks_mut(doc, |block| {
        crate::steps::count(1);
        if let Block::Header(b) = block {
            let (level, _, inlines) = &mut **b;
            // Haskell `Int` addition wraps around, so a very large shift gives a paragraph.
            let new_level = level.wrapping_add(by);
            if new_level < 1 {
                *block = Block::Para(std::mem::take(inlines));
            } else {
                *level = new_level;
            }
        }
    });
}

/// Removes the leading headings that shift to level zero. The last supplies the title.
fn take_leading_title(blocks: &mut Vec<Block>, by: i64) -> Option<MetaValue> {
    let leading = blocks
        .iter()
        .take_while(|block| matches!(block, Block::Header(b) if b.0.wrapping_add(by) == 0))
        .count();
    crate::steps::count(leading);
    match blocks.drain(..leading).next_back() {
        Some(Block::Header(b)) => {
            let (_, _, inlines) = *b;
            Some(MetaValue::MetaInlines(inlines))
        }
        _ => None,
    }
}

/// Builds the writer options from the settings. The caller adds the
/// syntax definitions after it reads them.
fn writer_options(settings: &Settings, extensions: weavon::Extensions) -> WriterOptions {
    let mut options = WriterOptions::default();
    options.extensions = extensions;
    options.native_features = settings.native.mode.is_native();
    options.tab_stop = settings.tab_stop;
    options.table_of_contents = settings.toc;
    options.list_of_figures = settings.lof;
    options.list_of_tables = settings.lot;
    options.incremental = settings.incremental;
    options.html_math_method = settings.html_math_method.clone();
    options.number_sections = settings.number_sections;
    options.number_offset = settings.number_offset.clone();
    options.section_divs = settings.section_divs;
    options.reference_links = settings.reference_links;
    options.dpi = settings.dpi;
    options.wrap_text = settings.wrap;
    options.columns = settings.columns;
    options.email_obfuscation = settings.email_obfuscation;
    options.identifier_prefix = settings.identifier_prefix.as_str().into();
    options.cite_method = settings.cite_method;
    options.html_q_tags = settings.html_q_tags;
    options.slide_level = settings.slide_level;
    options.top_level_division = settings.top_level_division;
    options.highlight_method = match settings.syntax_highlighting.as_str() {
        "default" => HighlightMethod::Default,
        "idiomatic" => HighlightMethod::Idiomatic,
        "none" => HighlightMethod::None,
        style => HighlightMethod::Style(style.into()),
    };
    options.listings = settings.syntax_highlighting == "idiomatic";
    options.highlight_style = match settings.syntax_highlighting.as_str() {
        "none" | "idiomatic" => None,
        "default" => Some("pygments".into()),
        style => Some(style.into()),
    };
    options.setext_headers = settings.setext_headings;
    options.list_tables = settings.list_tables;
    options.epub_subdirectory = settings.epub_subdirectory.as_str().into();
    options.epub_fonts = settings
        .epub_fonts
        .iter()
        .map(|s| s.as_str().into())
        .collect();
    options.epub_title_page = settings.epub_title_page;
    options.split_level = settings.split_level;
    options.chunk_template = settings.chunk_template.as_str().into();
    options.toc_depth = settings.toc_depth;
    options.reference_doc = settings.reference_doc.as_deref().map(Into::into);
    options.reference_location = settings.reference_location;
    options.figure_caption_position = settings.figure_caption_position;
    options.table_caption_position = settings.table_caption_position;
    options.prefer_ascii = settings.ascii;
    options.link_images = settings.link_images;
    options
}

/// Writes the log file in the JSON form of Pandoc.
fn write_log(path: &str, messages: &[LogMessage]) -> Result<()> {
    std::fs::write(path, log_text(messages))
        .map_err(|error| write_error(path, "withBinaryFile", &error))
}

/// Returns the log in the form of Pandoc: a JSON array with an indentation
/// of 4 spaces and no final newline. Each record has `type`, `verbosity`,
/// the fields of the message kind, and `pretty`.
pub fn log_text(messages: &[LogMessage]) -> String {
    use serde_json::Value;
    if messages.is_empty() {
        return "[]".to_owned();
    }
    let string = |text: &str| Value::String(text.to_owned());
    let mut out = String::from("[");
    for (index, message) in messages.iter().enumerate() {
        let debug = format!("{message:?}");
        let variant = debug.split(['(', ' ']).next().unwrap_or_default();
        let (kind, fields): (&str, Vec<(&str, Value)>) = match message {
            LogMessage::NotUtf8Encoded(source) => {
                ("NotUTF8Encoded", vec![("source", string(source))])
            }
            LogMessage::CouldNotDeduceFormat(extensions, format) => (
                variant,
                vec![
                    (
                        "extensions",
                        Value::Array(extensions.iter().map(|e| string(e)).collect()),
                    ),
                    ("format", string(format)),
                ],
            ),
            LogMessage::LoadedResource(original, found) => (
                variant,
                vec![("for", string(original)), ("from", string(found))],
            ),
            _ => (variant, Vec::new()),
        };
        let mut record: Vec<(&str, Value)> = vec![
            ("type", string(kind)),
            ("verbosity", string(message.level().label())),
        ];
        record.extend(fields);
        record.push(("pretty", string(&message.text())));
        out.push_str(if index == 0 { "\n    {" } else { ",\n    {" });
        for (position, (name, value)) in record.iter().enumerate() {
            out.push_str(if position == 0 {
                "\n        "
            } else {
                ",\n        "
            });
            out.push_str(&Value::String((*name).to_owned()).to_string());
            out.push_str(": ");
            match value {
                Value::Array(items) => {
                    out.push('[');
                    for (i, item) in items.iter().enumerate() {
                        out.push_str(if i == 0 {
                            "\n            "
                        } else {
                            ",\n            "
                        });
                        out.push_str(&item.to_string());
                    }
                    out.push_str(if items.is_empty() { "]" } else { "\n        ]" });
                }
                other => out.push_str(&other.to_string()),
            }
        }
        out.push_str("\n    }");
    }
    out.push_str("\n]");
    out
}

fn supports_embed_resources(name: &str) -> bool {
    matches!(
        name,
        "html" | "html4" | "html5" | "revealjs" | "s5" | "slidy" | "slideous" | "dzslides"
    )
}

/// The output formats that use the HTML template fields.
fn is_html_format(name: &str) -> bool {
    name == "chunkedhtml" || supports_embed_resources(name)
}

/// The output formats that are not text.
fn is_binary_format(name: &str) -> bool {
    matches!(
        name,
        "chunkedhtml" | "docx" | "odt" | "epub" | "epub2" | "epub3" | "pptx" | "pdf" | "xlsx"
    )
}

fn terminal_output_error(format: &str) -> Error {
    Error::App(
        format!(
            "Cannot write {format} output to terminal.\n\
         Specify an output file using the -o option, or use '-o -' to force output to stdout."
        )
        .into(),
    )
}

/// Runs the conversion with the settings and the input files of the command
/// line. The conversion runs on its own thread with the stack that the
/// nesting limit of the program needs, so the stack of the caller is safe.
pub fn run(settings: Settings, positional: Vec<String>) -> Result<()> {
    std::thread::Builder::new()
        .stack_size(crate::CONVERSION_STACK_BYTES)
        .spawn(move || run_on_this_thread(settings, positional))
        .map_err(|error| {
            Error::ShouldNeverHappen(format!("The conversion thread: {error}").into())
        })?
        .join()
        .unwrap_or_else(|_| {
            Err(Error::ShouldNeverHappen(
                "The conversion thread stopped.".into(),
            ))
        })
}

/// Runs the conversion on the thread of the caller, which must have the
/// stack of `run`.
pub(crate) fn run_on_this_thread(settings: Settings, positional: Vec<String>) -> Result<()> {
    run_with(settings, positional, RunHooks::default())
}

/// Runs the one conversion of a `weavon` process on the thread of the
/// caller. The process ends after it, so the document is not freed.
pub(crate) fn run_once(settings: Settings, positional: Vec<String>) -> Result<()> {
    let hooks = RunHooks {
        process_exits: true,
        ..RunHooks::default()
    };
    run_with(settings, positional, hooks)
}

/// The extra parts of a run for the native subcommands `build` and `watch`.
#[derive(Default)]
pub(crate) struct RunHooks<'a> {
    /// Gets the document as the writer gets it, after the filters and the
    /// native steps.
    pub capture: Option<&'a mut Option<Pandoc>>,
    /// Gets the output bytes. The run then writes no output file and
    /// nothing to standard output.
    pub output: Option<&'a mut Option<Vec<u8>>>,
    /// The host of a run without `--sandbox`. `None` gives `NativeHost`.
    pub host: Option<Box<dyn weavon::Host>>,
    /// `true` when the process ends after the run. The run then does not
    /// free the document, because the system frees the memory faster.
    pub process_exits: bool,
}

/// Runs the conversion as [`run_on_this_thread`] does, with the hooks.
pub(crate) fn run_with(
    settings: Settings,
    positional: Vec<String>,
    hooks: RunHooks<'_>,
) -> Result<()> {
    let RunHooks {
        capture,
        output,
        host,
        process_exits,
    } = hooks;
    let data_dir = settings
        .data_dir
        .clone()
        .unwrap_or_else(crate::default_user_data_dir);
    if settings.dump_args {
        let mut text = settings
            .output_file
            .clone()
            .unwrap_or_else(|| "-".to_owned());
        text.push('\n');
        let inputs = if positional.is_empty() {
            vec!["-".to_owned()]
        } else {
            positional
        };
        for input in inputs {
            text.push_str(&input);
            text.push('\n');
        }
        return crate::write_stdout(text.as_bytes());
    }
    let inputs = input_files(&settings, positional);

    let mut context = if settings.sandbox {
        Context::new(Box::new(SandboxHost::new(&settings, &inputs, &data_dir)))
    } else if let Some(host) = host {
        Context::new(host)
    } else {
        Context::native()
    };
    context.limits.max_nesting_depth = crate::CLI_MAX_NESTING_DEPTH;
    context.state.verbosity = settings.verbosity;
    context.state.trace = settings.trace;
    context.state.input_files = inputs.iter().map(|s| s.as_str().into()).collect();
    context.state.output_file = settings.output_file.as_deref().map(Into::into);
    context.state.user_data_dir = Some(data_dir.as_str().into());
    context.state.resource_path = settings
        .resource_path
        .iter()
        .map(|s| s.as_str().into())
        .collect();
    context.state.request_headers = settings
        .request_headers
        .iter()
        .map(|(k, v)| (k.as_str().into(), v.as_str().into()))
        .collect();
    context.state.no_check_certificate = settings.no_check_certificate;
    context.set_compat_mode(settings.native.mode);

    let result = convert(
        &settings,
        &inputs,
        &data_dir,
        &mut context,
        capture,
        process_exits,
    );
    if settings.native.mode.is_native() {
        native_steps::print_diagnostics(&settings.native, &context, result.as_ref().err());
    }
    // Pandoc writes the log after the conversion (so it reads its inputs
    // first) and before the output; a failure for warnings writes no output.
    // Pandoc writes no log when the conversion fails, so a file of that name stays.
    let bytes = result?;
    if let Some(path) = &settings.log_file {
        write_log(path, context.log())?;
    }
    if settings.fail_if_warnings
        && context
            .log()
            .iter()
            .any(|message| message.level() <= Verbosity::Warning)
    {
        return Err(Error::FailOnWarning);
    }
    if let Some(slot) = output {
        *slot = Some(bytes);
        return Ok(());
    }
    write_output(
        settings.output_file.as_deref().filter(|path| *path != "-"),
        &bytes,
    )
}

/// Writes the output to a file or to standard output.
fn write_output(output: Option<&str>, bytes: &[u8]) -> Result<()> {
    match output {
        // The output file is written also in sandbox mode, so it bypasses the host.
        Some(path) => {
            if let Some(parent) = std::path::Path::new(path).parent()
                && !parent.as_os_str().is_empty()
                && !parent.is_dir()
            {
                std::fs::create_dir_all(parent).map_err(|error| {
                    let name = parent.to_string_lossy();
                    // Pandoc names the first folder that it cannot make.
                    let failed = parent
                        .ancestors()
                        .filter(|a| !a.as_os_str().is_empty() && !a.is_dir())
                        .last()
                        .map_or(name.to_string(), |a| a.to_string_lossy().into_owned());
                    io_error(&failed, "createDirectory", &error)
                })?;
            }
            std::fs::write(path, bytes).map_err(|error| write_error(path, "withFile", &error))
        }
        None => crate::write_stdout(bytes),
    }
}

/// The writer of a conversion: a built-in writer, or a custom writer
/// script with its kind and the extension names that it sees.
enum OutputWriter {
    Builtin(weavon::Writer),
    Script(crate::lua::CustomScript, ScriptKind, Vec<weavon::ast::Text>),
}

impl OutputWriter {
    /// `true` when the writer uses the template text. A custom writer gets
    /// the template in its options.
    fn renders_template(&self) -> bool {
        match self {
            OutputWriter::Builtin(writer) => writer.renders_template(),
            OutputWriter::Script(..) => true,
        }
    }

    fn write(
        &mut self,
        doc: &Pandoc,
        options: &WriterOptions,
        context: &mut Context,
    ) -> Result<Output> {
        match self {
            OutputWriter::Builtin(writer) => writer.write(doc, options, context),
            OutputWriter::Script(script, kind, names) => {
                script.write(*kind, doc, options, names, context)
            }
        }
    }
}

fn convert(
    settings: &Settings,
    inputs: &[String],
    data_dir: &str,
    context: &mut Context,
    capture: Option<&mut Option<Pandoc>>,
    process_exits: bool,
) -> Result<Vec<u8>> {
    let output = settings.output_file.as_deref().filter(|path| *path != "-");
    let pdf_output = settings.to.as_deref() == Some("pdf")
        || output.and_then(format_from_extension) == Some("pdf");
    let standalone = settings.is_standalone() || pdf_output;
    let mode = settings.native.mode;
    // Native mode reads standard input with no `-f` first and takes the
    // format from the content (ADR 34 item 6).
    let mut stdin_bytes = None;
    let from = match &settings.from {
        Some(from) => from.clone(),
        None if mode.is_native() && (inputs.is_empty() || inputs == ["-"]) => {
            let bytes = input::read_stdin()?;
            let format = weavon::sniff_format(&bytes).format.to_owned();
            stdin_bytes = Some(bytes);
            format
        }
        None => guess_format(inputs, "markdown", context),
    };
    let to = settings
        .to
        .clone()
        .unwrap_or_else(|| guess_output_format(output, context));
    let from_spec = input::format_spec_with_mode(&from, mode)?;
    // Pandoc loads a custom reader script before it checks the extensions.
    // The script gets the options of each read when it reads.
    let script_options = (ReaderOptions::default(), WriterOptions::default());
    let script_options = crate::lua::Options {
        reader: &script_options.0,
        writer: &script_options.1,
    };
    let (mut reader, reader_extensions) =
        InputReader::select(&from_spec, settings, data_dir, script_options, context)?;
    let mut reader_options = reader_options(settings, reader_extensions, standalone);
    // The program applies `east_asian_line_breaks` after the reader; the
    // readers of Pandoc do not look at it.
    let east_asian_line_breaks = reader_options
        .extensions
        .contains(Extension::EastAsianLineBreaks);
    reader_options
        .extensions
        .disable(Extension::EastAsianLineBreaks);
    let to_spec = input::format_spec_with_mode(&to, mode)?;
    // The embedded engine writes the PDF from the document tree in this
    // process, so it needs no program and works in the sandbox. The steps
    // before it see the LaTeX writer, the default writer of PDF output.
    let embedded_pdf = pdf_output
        && mode.is_native()
        && settings.pdf_engine.as_deref() == Some(weavon_pdf::EMBEDDED_ENGINE);
    let (to_spec, pdf_plan) = if embedded_pdf {
        if let Some(writer) = settings.to.as_deref().filter(|to| *to != "pdf") {
            let base = format_spec(writer)?.name;
            return Err(Error::App(
                format!(
                    "pdf-engine {} is not compatible with output format {base}",
                    weavon_pdf::EMBEDDED_ENGINE
                )
                .into(),
            ));
        }
        (format_spec("latex")?, None)
    } else if pdf_output {
        let plan =
            weavon_pdf::resolve_pdf_plan(settings.to.as_deref(), settings.pdf_engine.as_deref())?;
        (format_spec(plan.writer())?, Some(plan))
    } else {
        (to_spec, None)
    };
    reader_options.output_format = Some(to_spec.name.clone());
    // Pandoc calls the `Template` function of a custom writer after it
    // loads the script, before the extension check; it compiles the text
    // only when it uses it.
    let mut script_template = None;
    let citeproc_enabled = settings.filters.contains(&Filter::Citeproc);
    let (writer, writer_extensions) = if crate::lua::is_script(&to_spec.name) {
        let mut script =
            crate::lua::load_custom(&to_spec.name, settings, data_dir, script_options, context)?;
        let kind = script.writer_kind()?;
        script_template = script.template(context)?;
        let (mut names, known) = script.extensions(&to_spec)?;
        if citeproc_enabled {
            names.retain(|name| name != "citations");
        }
        (OutputWriter::Script(script, kind, names), known)
    } else {
        let writer = formats::writer_with_mode(&to_spec.name, mode)
            .ok_or(Error::UnknownWriter(to_spec.name.clone()))?;
        let replacement = match to_spec.name.as_str() {
            "asciidoctor" => Some("use asciidoc instead"),
            "markdown_github" => Some("Use gfm instead."),
            _ => None,
        };
        if let Some(message) = replacement {
            context.report(LogMessage::Deprecated(to_spec.name.clone(), message.into()));
        }
        (
            OutputWriter::Builtin(writer),
            to_spec.extensions_with_mode(mode)?,
        )
    };
    let mut writer_extensions = writer_extensions;
    // Pandoc disables citations for the writer even with an explicit +citations.
    if citeproc_enabled {
        writer_extensions.disable(Extension::Citations);
    }
    let mut writer_options = writer_options(settings, writer_extensions);
    if settings.output_file.is_none()
        && !pdf_output
        && is_binary_format(&to_spec.name)
        && std::io::stdout().is_terminal()
    {
        return Err(terminal_output_error(&to_spec.name));
    }
    writer_options.epub_metadata = settings
        .epub_metadata
        .as_deref()
        .map(|path| read_epub_metadata(path, context).map(Into::into))
        .transpose()?;
    let files = TemplateFiles::new(settings, data_dir);
    let mut writer = writer;
    let template = match (&settings.template, &writer) {
        (Some(name), _) => Some(find_template(name, &to_spec.name, &files, context)?),
        // A custom writer gives its template in the global `Template`.
        (None, OutputWriter::Script(..)) if standalone => {
            let Some(text) = script_template else {
                return Err(Error::NoTemplate(to_spec.name.clone()));
            };
            let text = TemplateText {
                path: to_spec.name.to_string(),
                text,
                is_file: true,
            };
            Some(crate::template::compile(&text, &files, context)?)
        }
        (None, _) if standalone => {
            let text = crate::template::default_template(&to_spec.name, &files, context)?;
            Some(crate::template::compile(&text, &files, context)?)
        }
        (None, _) => None,
    };
    let syntax_definitions = read_syntax_definitions(settings, context)?;
    // Pandoc reads the template, then the theme file, then the include files.
    let style = settings.syntax_highlighting.as_str();
    let highlight_theme = if !matches!(style, "none" | "default" | "idiomatic") {
        load_highlight_theme(style, |path| {
            context
                .host()
                .read_file_limited(path, weavon_highlight::MAX_THEME_BYTES)
        })?
    } else {
        None
    };
    if standalone
        && !writer.renders_template()
        && weavon_data::default_template(&to_spec.name).is_some()
    {
        return Err(subsystem::missing(Subsystem::Templates));
    }
    // Pandoc reads the before-body files, then the after-body files, then the header files.
    let mut includes = Includes::default();
    for (paths, texts) in [
        (&settings.include_before_body, &mut includes.before),
        (&settings.include_after_body, &mut includes.after),
        (&settings.include_in_header, &mut includes.header),
    ] {
        for path in paths {
            let bytes = read_include(path, settings, context)?;
            check_utf8(path, &bytes)?;
            // Pandoc cleans an include file as a template (cli-R9-05).
            texts.push(String::from_utf8_lossy(&clean_template(bytes)).into_owned());
        }
    }
    reader_options.abbreviations = abbreviations(settings, data_dir, context)?
        .into_iter()
        .map(Into::into)
        .collect();
    let file_metadata = read_metadata_files(
        settings,
        data_dir,
        &metadata_options(&reader_options, &from_spec.name),
        context,
    )?;

    if pdf_output && settings.output_file.is_none() && std::io::stdout().is_terminal() {
        return Err(terminal_output_error("pdf"));
    }
    let raw = read_inputs(inputs, stdin_bytes, context)?;
    read_sandbox_named_files(settings, context)?;
    load_translations(
        reader_language(settings).as_deref(),
        Phase::Reader,
        data_dir,
        context,
    );
    // The reader takes the input bytes, so they are freed before the writer runs.
    let mut doc = reader.read(&from_spec.name, settings, raw, &reader_options, context)?;

    // Pandoc keeps the line breaks for a writer that has the extension
    // too and keeps the line breaks of the source (`--wrap=preserve`).
    if east_asian_line_breaks
        && !(writer_options
            .extensions
            .contains(Extension::EastAsianLineBreaks)
            && settings.wrap == WrapOption::WrapPreserve)
    {
        remove_east_asian_line_breaks(&mut doc);
    }
    apply_metadata(&mut doc, file_metadata, settings);
    add_citation_metadata(&mut doc, settings);
    // Transclusion, diagrams, cross-references and the citation lockfile
    // run before the filters, so they come before `--citeproc` (ADR 34
    // items 9, 10 and 11).
    if mode.is_native() {
        native_steps::expand(
            &mut doc,
            inputs,
            &reader_options,
            &to_spec.name,
            settings,
            context,
        )?;
    }
    // A filter gets the reader options as the reader of Pandoc has them.
    if east_asian_line_breaks {
        reader_options
            .extensions
            .enable(Extension::EastAsianLineBreaks);
    }
    // Pandoc gives a format without default extensions (`json`, `native`,
    // `docbook`) the extension set of its option defaults, `auto_identifiers`
    // (cli-R9-13). The filters see it; the reader has run.
    if weavon::default_extensions(&from_spec.name).is_empty() {
        reader_options.extensions.enable(Extension::AutoIdentifiers);
    }
    // A Lua filter sees the writer options, so they are ready before the filters.
    writer_options.syntax_definitions = syntax_definitions;
    writer_options.highlight_theme = highlight_theme;
    // Pandoc ignores the template text of a format without a default
    // template; its writer takes the presence of a template as the
    // standalone flag.
    writer_options.template = template.map(|template| {
        if writer.renders_template() {
            template
        } else {
            Default::default()
        }
    });
    let curdir = context.host().working_directory().unwrap_or_default();
    writer_options.variables = crate::template::variables(
        settings,
        inputs,
        &includes,
        &curdir,
        context.limits.max_nesting_depth,
    )?;
    let pdf_engine = pdf_plan.as_ref().map(|plan| plan.program()).or_else(|| {
        settings
            .pdf_engine
            .as_deref()
            .filter(|_| to_spec.name == "ms")
    });
    if let Some(engine) = pdf_engine
        && writer_options.variables.get("pdf-engine").is_none()
    {
        writer_options
            .variables
            .insert("pdf-engine", weavon_templates::Val::text(engine));
    }
    // The writer options as a Lua filter sees them: the option defaults of
    // Pandoc for a format without default extensions, and no number offset
    // when the command line gives none (oracle matrix `tests/data/lua-options.json`).
    let mut lua_writer_options = writer_options.clone();
    if weavon::default_extensions(&to_spec.name).is_empty() {
        lua_writer_options
            .extensions
            .enable(Extension::AutoIdentifiers);
    }
    if settings.number_offset == Settings::default().number_offset {
        lua_writer_options.number_offset.clear();
    }
    for filter in &settings.filters {
        doc = match filter {
            Filter::Json(path) => crate::filter::run(
                path,
                &doc,
                std::slice::from_ref(&to_spec.name),
                data_dir,
                &reader_options,
                context,
            )?,
            Filter::Lua(path) => {
                let options = crate::lua::Options {
                    reader: &reader_options,
                    writer: &lua_writer_options,
                };
                crate::lua::run(
                    path,
                    &mut doc,
                    &to_spec.name,
                    settings,
                    data_dir,
                    options,
                    context,
                )?;
                doc
            }
            Filter::Citeproc => {
                run_citeproc(
                    &mut doc,
                    settings,
                    &reader_options,
                    &from_spec.name,
                    context,
                )?;
                doc
            }
        };
    }
    load_translations(
        document_language(&doc).as_deref(),
        Phase::Writer,
        data_dir,
        context,
    );
    // Pandoc shifts the headings after the filters.
    shift_headings(&mut doc, settings.shift_heading_level_by);
    if mode.is_native() {
        native_steps::clean(&mut doc, &settings.native, &to_spec.name);
    }
    if let Some(slot) = capture {
        *slot = Some(doc.clone());
    }
    if let Some(dir) = &settings.extract_media {
        extract_media(dir, &mut doc, settings, context)?;
    }
    if is_html_format(&to_spec.name) && writer_options.template.is_some() {
        crate::template::page_title_fallback(&mut writer_options.variables, &doc, context);
    }
    if embedded_pdf {
        return weavon_pdf::write_embedded_pdf_from_writer_options(&doc, &writer_options, context);
    }
    if let Some(plan) = pdf_plan {
        let variables = writer_options
            .variables
            .0
            .iter()
            .filter_map(|(name, value)| match value {
                weavon_templates::Val::Simple(text) => {
                    Some((name.as_str().into(), text.render(None).into()))
                }
                _ => None,
            })
            .collect();
        let engine_arguments: Vec<weavon::ast::Text> = settings
            .pdf_engine_opts
            .iter()
            .map(|s| s.as_str().into())
            .collect();
        return weavon_pdf::make_pdf(
            &plan,
            &doc,
            &writer_options,
            context,
            &mut weavon::NativeHost,
            weavon_pdf::PdfOptions {
                engine_arguments: &engine_arguments,
                variables,
                stderr: Some(&mut std::io::stderr()),
            },
            |doc, options, context| writer.write(doc, options, context),
        );
    }
    // The process ends after this write, so the layout trees of a built-in
    // writer need not be freed. A Lua writer can make many trees in a loop,
    // so its trees are freed.
    if process_exits && matches!(writer, OutputWriter::Builtin(_)) {
        weavon_layout::set_skip_drop_on_exit(true);
    }
    let bytes = match writer.write(&doc, &writer_options, context)? {
        Output::Text(text) => {
            let mut text = text.into_string();
            if settings.embed_resources && supports_embed_resources(&to_spec.name) {
                text = weavon_embed::embed_resources(&text, context)?;
            }
            let empty_bibliography =
                text.is_empty() && matches!(to_spec.name.as_str(), "bibtex" | "biblatex");
            if !standalone && !empty_bibliography && !text.ends_with('\n') {
                text.push('\n');
            }
            if settings.eol == Eol::Crlf {
                text = text.replace('\n', "\r\n");
            }
            text.into_bytes()
        }
        Output::Binary(bytes) => bytes,
    };
    if process_exits {
        std::mem::forget(doc);
    }
    Ok(bytes)
}
