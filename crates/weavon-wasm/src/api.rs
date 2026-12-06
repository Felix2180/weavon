//! The safe operations of the module.
//!
//! Each operation takes the bytes of a JSON request and returns a
//! [`WasmOutput`]. On success, `code` is [`CODE_OK`] and `data` holds the
//! output bytes. On failure, `code` is one of the other `CODE_` constants
//! and `data` holds the UTF-8 JSON object `{"error": "..."}`.
//!
//! Each operation:
//!
//! - runs on [`PureHost::sandboxed`] with the limits of
//!   [`Limits::restricted`], so it does not read or write host files, use
//!   the network or read the environment;
//! - sets no deadline, because `std::time::Instant::now` stops the module
//!   on `wasm32-unknown-unknown`;
//! - rejects an input larger than [`MAX_INPUT_BYTES`] and an output larger
//!   than [`MAX_OUTPUT_BYTES`];
//! - frees each document tree with [`drop_deep`], so a deep tree does not
//!   overflow the small stack of a WebAssembly module.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use weavon::formats;
use weavon::lint::{LintOptions, lint_document};
use weavon::pipeline::{PipelineOptions, PipelineResult, ReadDocument, convert_bytes, read_bytes};
use weavon::rag::{
    ChunkOptions, chunk_document, chunks_to_jsonl, clean_ast_for_llm, resolve_relative_urls,
};
use weavon::templates::{CompileError, Template};
use weavon_ast::Pandoc;
use weavon_ast::diff::{DiffOptions, diff_documents, render_criticmarkup_diff};
use weavon_ast::drop_deep;
use weavon_core::{
    CompatMode, Context, DiagnosticFormat, Error, Extension, HtmlMathMethod, Limits, MediaItem,
    Output, PureHost, SniffConfidence, WriterOptions, default_extensions, is_safe_media_segment,
    render_human, render_json, render_sarif, templates::Val,
};

use crate::base64;

/// The call succeeded.
pub const CODE_OK: i32 = 0;
/// An argument or a request field is not valid.
pub const CODE_INVALID_ARG: i32 = 1;
/// The conversion failed.
pub const CODE_CONVERT: i32 = 2;
/// Weavon stopped on an internal error.
pub const CODE_PANIC: i32 = 3;
/// The request or a text input is not valid UTF-8.
pub const CODE_UTF8: i32 = 4;

/// The largest input in bytes: the text or decoded bytes of the document
/// plus the decoded media files (16 MiB).
pub const MAX_INPUT_BYTES: usize = 16 << 20;
/// The largest serialized JSON request buffer in bytes (32 MiB, covering
/// base64 expansion of a 16 MiB binary input or two 16 MiB diff inputs).
pub const MAX_REQUEST_BYTES: usize = MAX_INPUT_BYTES * 2;
/// The largest output in bytes (32 MiB).
pub const MAX_OUTPUT_BYTES: usize = 32 << 20;
/// The maximum nesting depth accepted by WebAssembly calls (matching the C ABI).
pub const MAX_NESTING_DEPTH: usize = 512;
/// The largest number of media files in one request.
pub const MAX_MEDIA_FILES: usize = 256;
/// The largest token count of one chunk that [`chunk`] accepts. A larger
/// value becomes this value.
pub const MAX_CHUNK_TOKENS: usize = 1 << 20;

/// The result of an operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmOutput {
    /// [`CODE_OK`] or one of the error codes.
    pub code: i32,
    /// The output bytes, or the JSON error object.
    pub data: Vec<u8>,
}

impl WasmOutput {
    /// Returns a successful result.
    pub fn ok(data: Vec<u8>) -> Self {
        WasmOutput {
            code: CODE_OK,
            data,
        }
    }

    /// Returns a failed result with the JSON object `{"error": message}`.
    pub fn error(code: i32, message: &str) -> Self {
        let data = serde_json::json!({ "error": message }).to_string();
        WasmOutput {
            code,
            data: data.into_bytes(),
        }
    }

    /// Returns `true` when the operation succeeded.
    pub fn is_ok(&self) -> bool {
        self.code == CODE_OK
    }
}

/// Why an operation failed.
#[derive(Debug)]
enum Failure {
    InvalidArg(String),
    Utf8(String),
    Convert(String),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        match error {
            Error::Utf8Decoding {
                source,
                offset,
                byte,
            } => Failure::Utf8(format_utf8_error(&source, offset, byte)),
            _ => Failure::Convert(error.to_string()),
        }
    }
}

fn format_utf8_error(source: &str, offset: u64, byte: u8) -> String {
    if source.is_empty() {
        format!(
            "UTF-8 decoding error at byte offset {offset} ({byte:02x}).\n\
             The input must be a UTF-8 encoded text."
        )
    } else {
        format!(
            "UTF-8 decoding error in {source} at byte offset {offset} ({byte:02x}).\n\
             The input must be a UTF-8 encoded text."
        )
    }
}

fn invalid(message: impl Into<String>) -> Failure {
    Failure::InvalidArg(message.into())
}

/// Makes the result of an operation. An output larger than
/// [`MAX_OUTPUT_BYTES`] is a conversion error.
fn finish(result: Result<Vec<u8>, Failure>) -> WasmOutput {
    match result {
        Ok(bytes) if bytes.len() > MAX_OUTPUT_BYTES => WasmOutput::error(
            CODE_CONVERT,
            &format!("the output is larger than the limit of {MAX_OUTPUT_BYTES} bytes."),
        ),
        Ok(bytes) => WasmOutput::ok(bytes),
        Err(Failure::InvalidArg(message)) => WasmOutput::error(CODE_INVALID_ARG, &message),
        Err(Failure::Utf8(message)) => WasmOutput::error(CODE_UTF8, &message),
        Err(Failure::Convert(message)) => WasmOutput::error(CODE_CONVERT, &message),
    }
}

/// Decodes a JSON request. An unknown field is an error, so a typing error
/// in a field name does not go unseen.
fn parse<T: DeserializeOwned>(request: &[u8]) -> Result<T, Failure> {
    if request.len() > MAX_REQUEST_BYTES {
        return Err(invalid(format!(
            "the request is larger than the limit of {MAX_REQUEST_BYTES} bytes."
        )));
    }
    let text = std::str::from_utf8(request)
        .map_err(|_| Failure::Utf8("the request is not valid UTF-8.".to_owned()))?;
    serde_json::from_str(text)
        .map_err(|error| invalid(format!("the request is not valid: {error}")))
}

/// Rejects a text input that is larger than [`MAX_INPUT_BYTES`].
fn check_input(name: &str, input: &[u8]) -> Result<(), Failure> {
    if input.len() > MAX_INPUT_BYTES {
        return Err(invalid(format!(
            "{name} is larger than the limit of {MAX_INPUT_BYTES} bytes."
        )));
    }
    Ok(())
}

/// The limits of each operation: [`Limits::restricted`] with the input and
/// output limits of the module and lower limits for resources and archives.
fn wasm_limits() -> Limits {
    let mut limits = Limits::restricted();
    limits.max_input_size = MAX_INPUT_BYTES as u64;
    limits.max_output_size = MAX_OUTPUT_BYTES as u64;
    limits.max_resource_size = MAX_INPUT_BYTES as u64;
    limits.max_embedded_size = MAX_OUTPUT_BYTES as u64;
    limits.max_archive_size = limits.max_archive_size.min((MAX_OUTPUT_BYTES * 2) as u64);
    limits.max_nesting_depth = MAX_NESTING_DEPTH;
    limits
}

/// Returns a context with no system access, the limits of the module and
/// no deadline.
fn sandboxed_context(mode: CompatMode, source_date_epoch: Option<i64>) -> Context {
    let mut context = Context::new(Box::new(PureHost::sandboxed()));
    context.limits = wasm_limits();
    context.set_compat_mode(mode);
    context.set_deadline(None);
    if source_date_epoch.is_some() {
        context.set_source_date_epoch(source_date_epoch);
    }
    context
}

/// Returns an optional format name. An empty name is no name.
fn format_name(from: Option<&str>) -> Option<&str> {
    from.filter(|name| !name.is_empty())
}

// ---------------------------------------------------------------------------
// version and sniff_format

/// The Cargo features of the module and whether each one is on.
fn features() -> Vec<&'static str> {
    let all = cfg!(feature = "all-formats");
    let epub = cfg!(feature = "epub") || all;
    let core = cfg!(feature = "core-bundle") || all;
    [
        ("markdown", core),
        ("html", core || epub),
        ("pdf", cfg!(feature = "pdf")),
        ("latex", cfg!(feature = "latex") || all),
        ("office", cfg!(feature = "office") || all),
        ("epub", epub),
        ("academic", cfg!(feature = "academic") || all),
        ("all-formats", all),
    ]
    .into_iter()
    .filter_map(|(name, on)| on.then_some(name))
    .collect()
}

/// Returns `{"version", "pandoc_version", "features"}` as JSON.
pub fn version() -> WasmOutput {
    let value = serde_json::json!({
        "version": weavon::WEAVON_VERSION,
        "pandoc_version": weavon::PANDOC_VERSION,
        "features": features(),
    });
    WasmOutput::ok(value.to_string().into_bytes())
}

/// Returns the input format of `bytes` as JSON: `{"format": "docx"}`, or
/// `{"format": null}` when no format signature matches.
pub fn sniff_format(bytes: &[u8]) -> WasmOutput {
    finish(check_input("input", bytes).map(|()| {
        let found = weavon_core::sniff_format(bytes);
        let format = (found.confidence != SniffConfidence::Fallback).then_some(found.format);
        serde_json::json!({ "format": format })
            .to_string()
            .into_bytes()
    }))
}

// ---------------------------------------------------------------------------
// convert

/// The request of [`convert`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConvertRequest {
    input: Option<String>,
    input_base64: Option<String>,
    from: Option<String>,
    to: String,
    #[serde(default)]
    standalone: bool,
    compat: Option<String>,
    math: Option<String>,
    source_date_epoch: Option<i64>,
    pdf_engine: Option<String>,
    #[serde(default)]
    media: BTreeMap<String, String>,
    #[serde(default)]
    main_content: bool,
    #[serde(default)]
    clean: bool,
    base_url: Option<String>,
}

/// Converts a document.
///
/// The request fields are: `input` (text) or `input_base64` (bytes), `from`
/// (`None` sniffs the bytes in native mode and uses `markdown` in compat
/// mode), `to`, `standalone`, `compat` (`native` or `pandoc-3.14`), `math`
/// (`mathml`, `plain` or `svg`), `source_date_epoch`, `pdf_engine`
/// (`embedded`), `media` (a map from relative path to base64 bytes),
/// `main_content`, `clean` and `base_url`. Compat mode refuses `math` `svg`,
/// PDF output, `main_content`, `clean` and `base_url`, as they are native
/// features.
pub fn convert(request: &[u8]) -> WasmOutput {
    finish(parse(request).and_then(convert_request))
}

fn convert_request(request: ConvertRequest) -> Result<Vec<u8>, Failure> {
    let mode = compat_mode(request.compat.as_deref())?;
    let math = math_method(request.math.as_deref(), mode)?;
    if !mode.is_native() && (request.main_content || request.clean || request.base_url.is_some()) {
        return Err(invalid(
            "main_content, clean and base_url need native mode. Remove compat or set it to \"native\".",
        ));
    }
    let pdf = formats::format_spec_with_mode(&request.to, CompatMode::Native).name == "pdf";
    check_pdf_request(pdf, mode, request.pdf_engine.as_deref())?;
    let input = input_bytes(request.input, request.input_base64.as_deref())?;
    let budget = MAX_INPUT_BYTES - input.len();
    let mut context = sandboxed_context(mode, request.source_date_epoch);
    add_media(&request.media, budget, &mut context)?;
    let from = format_name(request.from.as_deref());
    if pdf {
        let urls = Urls {
            clean: request.clean,
            base_url: request.base_url.as_deref(),
        };
        let document = Document {
            input: &input,
            from,
        };
        return convert_pdf(&document, request.main_content, urls, &mut context);
    }
    let mut options = PipelineOptions::new(mode, request.to.as_str());
    options.from = from.map(str::to_owned);
    options.writer_options.html_math_method = math;
    options.main_content = request.main_content;
    options.clean = request.clean;
    options.base_url = request.base_url;
    if request.standalone {
        options.reader_options.standalone = true;
        let writer_name = formats::format_spec_with_mode(&request.to, mode).name;
        let renders = formats::writer_with_mode(&writer_name, mode)
            .is_some_and(|writer| writer.renders_template());
        if renders {
            options.writer_options.template = default_template(&writer_name, mode, &context)?;
            if options
                .writer_options
                .variables
                .get("pandoc-version")
                .is_none()
            {
                options
                    .writer_options
                    .variables
                    .insert("pandoc-version", Val::text(weavon::PANDOC_VERSION));
            }
        }
    }
    let PipelineResult {
        output, document, ..
    } = convert_bytes(&input, None, &options, &mut context)?;
    drop_deep(document);
    Ok(match output {
        Output::Binary(bytes) => bytes,
        Output::Text(mut text) => {
            // The program ends a fragment with a line break, as Pandoc does.
            if !request.standalone && !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.into_string().into_bytes()
        }
    })
}

fn compat_mode(value: Option<&str>) -> Result<CompatMode, Failure> {
    match value {
        None => Ok(CompatMode::Native),
        Some(value) => CompatMode::parse(value)
            .ok_or_else(|| invalid("compat must be \"native\" or \"pandoc-3.14\".")),
    }
}

/// Decodes `math`. SVG math is a native feature, so compat mode refuses
/// `svg`.
fn math_method(value: Option<&str>, mode: CompatMode) -> Result<HtmlMathMethod, Failure> {
    match value {
        None | Some("mathml") => Ok(HtmlMathMethod::MathMl),
        Some("plain") => Ok(HtmlMathMethod::PlainMath),
        Some("svg") if mode.is_native() => Ok(HtmlMathMethod::MathSvg),
        Some("svg") => Err(invalid(
            "math \"svg\" needs native mode. Remove compat or set it to \"native\".",
        )),
        Some(_) => Err(invalid("math must be \"mathml\", \"plain\" or \"svg\".")),
    }
}

/// Checks `to` and `pdf_engine` for PDF output. PDF is a native output that
/// only the embedded engine writes, and only with the `pdf` feature.
fn check_pdf_request(pdf: bool, mode: CompatMode, engine: Option<&str>) -> Result<(), Failure> {
    if !pdf {
        return match engine {
            None => Ok(()),
            Some(_) => Err(invalid("pdf_engine needs to = \"pdf\".")),
        };
    }
    if mode.is_compat() {
        return Err(invalid(
            "PDF output needs native mode. Remove compat or set it to \"native\".",
        ));
    }
    match engine {
        None | Some("embedded") => pdf_available(),
        Some(other) => Err(invalid(format!(
            "unknown pdf_engine \"{other}\". The WebAssembly module has only \"embedded\"."
        ))),
    }
}

#[cfg(feature = "pdf")]
fn pdf_available() -> Result<(), Failure> {
    Ok(())
}

#[cfg(not(feature = "pdf"))]
fn pdf_available() -> Result<(), Failure> {
    Err(invalid(
        "PDF output needs the \"pdf\" feature, and this module does not have it.",
    ))
}

/// Returns the document bytes of `input` or `input_base64`.
fn input_bytes(input: Option<String>, input_base64: Option<&str>) -> Result<Vec<u8>, Failure> {
    match (input, input_base64) {
        (Some(text), None) => {
            check_input("input", text.as_bytes())?;
            Ok(text.into_bytes())
        }
        (None, Some(encoded)) => base64::decode(encoded, MAX_INPUT_BYTES)
            .map_err(|error| invalid(format!("input_base64 {error}."))),
        (Some(_), Some(_)) => Err(invalid("give input or input_base64, not both.")),
        (None, None) => Err(invalid("give input or input_base64.")),
    }
}

/// Decodes the media files and adds them to the media of `context`. Each
/// path is relative, and each part of it is a safe file name. The decoded
/// files together have at most `budget` bytes.
fn add_media(
    media: &BTreeMap<String, String>,
    budget: usize,
    context: &mut Context,
) -> Result<(), Failure> {
    if media.len() > MAX_MEDIA_FILES {
        return Err(invalid(format!(
            "media has more than {MAX_MEDIA_FILES} files."
        )));
    }
    let mut left = budget;
    for (path, encoded) in media {
        if !is_safe_media_path(path) {
            return Err(invalid(format!(
                "the media path \"{path}\" is not a safe relative path."
            )));
        }
        let contents = base64::decode(encoded, left).map_err(|error| match error {
            base64::DecodeError::TooLarge { .. } => invalid(format!(
                "the input and the media files are larger than the limit of {MAX_INPUT_BYTES} bytes."
            )),
            other => invalid(format!("the media file \"{path}\" {other}.")),
        })?;
        left -= contents.len();
        let item = MediaItem {
            mime_type: media_type(path).into(),
            contents,
        };
        context.media.insert(path.as_str(), item);
    }
    Ok(())
}

/// Returns `true` for a relative path with `/` between its parts, where
/// each part is a safe file name: no `..`, no absolute path and no drive.
fn is_safe_media_path(path: &str) -> bool {
    !path.is_empty() && path.split('/').all(is_safe_media_segment)
}

/// Returns the MIME type of a media file from its file name extension.
fn media_type(path: &str) -> &'static str {
    let extension = path.rsplit_once('.').map_or("", |(_, extension)| extension);
    match extension.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// Compiles the default template of a writer from the embedded data.
fn default_template(
    writer: &str,
    mode: CompatMode,
    context: &Context,
) -> Result<Option<Template>, Failure> {
    let Some(source) = weavon_data::default_template(writer) else {
        return Ok(None);
    };
    let owned;
    let source = if mode.is_native() && matches!(writer, "html" | "html5" | "html4") {
        owned = source.replacen(
            "<meta name=\"generator\" content=\"pandoc $pandoc-version$\" />",
            &format!(
                "<meta name=\"generator\" content=\"weavon {}\" />",
                weavon::WEAVON_VERSION
            ),
            1,
        );
        owned.as_str()
    } else {
        source
    };
    let mut load = |path: &str| -> Result<String, Error> {
        let name = path.rsplit('/').next().unwrap_or(path);
        weavon_data::data_file(&format!("templates/{name}"))
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .map(str::to_owned)
            .ok_or_else(|| Error::CouldNotFindDataFile(path.into()))
    };
    let name = format!("templates/default.{writer}");
    let max_depth = context.limits.max_nesting_depth;
    Template::compile(&name, source, max_depth, &mut load)
        .map(Some)
        .map_err(|error| match error {
            CompileError::Partial(error) => Failure::from(error),
            other => Failure::Convert(format!("the template '{other}' is not valid.")),
        })
}

/// The URL settings of a read: `clean` cleans the tree for a language
/// model, and `base_url` resolves relative links and images.
#[derive(Clone, Copy)]
struct Urls<'a> {
    clean: bool,
    base_url: Option<&'a str>,
}

/// Reads the input in native mode and writes PDF with the embedded engine.
fn convert_pdf(
    document: &Document<'_>,
    main_content: bool,
    urls: Urls<'_>,
    context: &mut Context,
) -> Result<Vec<u8>, Failure> {
    let mut tree = read(document, main_content, false, context)?.document;
    if urls.clean {
        clean_ast_for_llm(&mut tree, urls.base_url);
    } else if let Some(base) = urls.base_url {
        resolve_relative_urls(&mut tree, base);
    }
    let pdf = write_pdf(&tree, context);
    drop_deep(tree);
    pdf
}

/// Writes PDF 1.7 with the embedded engine. It runs no program.
#[cfg(feature = "pdf")]
fn write_pdf(doc: &Pandoc, context: &mut Context) -> Result<Vec<u8>, Failure> {
    let mut options = WriterOptions::default();
    options.native_features = true;
    Ok(weavon_pdf::write_embedded_pdf_from_writer_options(
        doc, &options, context,
    )?)
}

#[cfg(not(feature = "pdf"))]
fn write_pdf(_doc: &Pandoc, _context: &mut Context) -> Result<Vec<u8>, Failure> {
    pdf_available().map(|()| Vec::new())
}

// ---------------------------------------------------------------------------
// Reads in native mode

/// One input document and its format. `None` sniffs the bytes.
struct Document<'a> {
    input: &'a [u8],
    from: Option<&'a str>,
}

/// The source name of an input in messages and lint output.
const SOURCE_NAME: &str = "input";

/// Reads a document in native mode, as the subcommands of the program do.
fn read(
    document: &Document<'_>,
    main_content: bool,
    clean: bool,
    context: &mut Context,
) -> Result<ReadDocument, Failure> {
    Ok(read_bytes(
        document.input,
        SOURCE_NAME,
        document.from,
        main_content,
        clean,
        context,
    )?)
}

// ---------------------------------------------------------------------------
// diff

/// The request of [`diff`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DiffRequest {
    old: String,
    new: String,
    from: Option<String>,
    to: Option<String>,
    author: Option<String>,
    date: Option<String>,
    source_date_epoch: Option<i64>,
}

/// Compares two documents in native mode.
///
/// The request fields are: `old`, `new`, `from` (default: sniff each
/// input), `to` (`criticmarkup` (the default), `html`, `markdown`, `json`,
/// `docx` with the `office` feature, or `pdf` with the `pdf` feature),
/// `author`, `date` and `source_date_epoch`.
pub fn diff(request: &[u8]) -> WasmOutput {
    finish(parse(request).and_then(diff_request))
}

fn diff_request(request: DiffRequest) -> Result<Vec<u8>, Failure> {
    check_input("old", request.old.as_bytes())?;
    check_input("new", request.new.as_bytes())?;
    let to = request.to.as_deref().unwrap_or("criticmarkup");
    let (writer, extra) = match to {
        "criticmarkup" => (None, None),
        "html" | "html5" => (Some("html"), None),
        "markdown" | "md" => (Some("markdown"), Some(Extension::XCriticmarkup)),
        "docx" => (Some("docx"), None),
        "json" => (Some("json"), None),
        "pdf" => {
            pdf_available()?;
            (Some("pdf"), None)
        }
        _ => {
            return Err(invalid(format!(
                "unknown diff format \"{to}\". The formats are criticmarkup, html, markdown, docx, json and pdf."
            )));
        }
    };
    let from = format_name(request.from.as_deref());
    let mut context = sandboxed_context(CompatMode::Native, request.source_date_epoch);
    let old = Document {
        input: request.old.as_bytes(),
        from,
    };
    let new = Document {
        input: request.new.as_bytes(),
        from,
    };
    let old = read(&old, false, false, &mut context)?.document;
    let new = match read(&new, false, false, &mut context) {
        Ok(read) => read.document,
        Err(failure) => {
            drop_deep(old);
            return Err(failure);
        }
    };
    let options = DiffOptions {
        author: request.author.map(Into::into),
        date: request.date.map(Into::into),
        ..DiffOptions::default()
    };
    let document = diff_documents(&old, &new, &options).document;
    drop_deep(old);
    drop_deep(new);
    // The embedded engine draws the `insertion` and `deletion` marks as
    // colored, underlined and struck-through text.
    let output = match writer {
        None => Ok(Output::Text(render_criticmarkup_diff(&document).into())),
        Some("pdf") => write_pdf(&document, &mut context).map(Output::Binary),
        Some(name) => write_native(&document, name, extra, &mut context),
    };
    drop_deep(document);
    Ok(match output? {
        Output::Binary(bytes) => bytes,
        Output::Text(mut text) => {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            text.into_string().into_bytes()
        }
    })
}

/// Writes a document with a native writer and its default extensions.
fn write_native(
    doc: &Pandoc,
    name: &str,
    extra: Option<Extension>,
    context: &mut Context,
) -> Result<Output, Failure> {
    let writer = formats::writer_with_mode(name, CompatMode::Native)
        .ok_or_else(|| Error::UnknownWriter(name.into()))?;
    let mut options = WriterOptions::default();
    options.extensions = default_extensions(name);
    options.native_features = true;
    if let Some(extension) = extra {
        options.extensions.enable(extension);
    }
    Ok(writer.write(doc, &options, context)?)
}

// ---------------------------------------------------------------------------
// chunk

/// The request of [`chunk`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChunkRequest {
    input: String,
    from: Option<String>,
    max_tokens: Option<usize>,
    overlap_tokens: Option<usize>,
    #[serde(default)]
    main_content: bool,
    #[serde(default)]
    clean: bool,
}

/// Splits a document into chunks for retrieval, as JSON Lines.
///
/// The request fields are: `input`, `from`, `max_tokens` (default 512, at
/// most [`MAX_CHUNK_TOKENS`]), `overlap_tokens` (default 64, less than
/// `max_tokens`), `main_content` and `clean`. The chunks together have at
/// most [`MAX_OUTPUT_BYTES`] bytes.
pub fn chunk(request: &[u8]) -> WasmOutput {
    finish(parse(request).and_then(chunk_request))
}

fn chunk_request(request: ChunkRequest) -> Result<Vec<u8>, Failure> {
    check_input("input", request.input.as_bytes())?;
    let defaults = ChunkOptions::default();
    let max_tokens = request
        .max_tokens
        .unwrap_or(defaults.max_tokens)
        .clamp(1, MAX_CHUNK_TOKENS);
    let overlap_tokens = request
        .overlap_tokens
        .unwrap_or(defaults.overlap_tokens)
        .min(max_tokens - 1);
    let options = ChunkOptions {
        max_tokens,
        overlap_tokens,
        ..defaults
    };
    let document = Document {
        input: request.input.as_bytes(),
        from: format_name(request.from.as_deref()),
    };
    let mut context = sandboxed_context(CompatMode::Native, None);
    let loaded = read(&document, request.main_content, request.clean, &mut context)?;
    let chunks = chunk_document(&loaded.document, &options, &mut context);
    drop_deep(loaded.document);
    Ok(chunks_to_jsonl(&chunks?).into_bytes())
}

// ---------------------------------------------------------------------------
// lint

/// The request of [`lint`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LintRequest {
    input: String,
    from: Option<String>,
    format: Option<String>,
}

/// Checks a document in native mode.
///
/// The request fields are: `input`, `from` and `format` (`json` (the
/// default), `sarif` or `human`).
pub fn lint(request: &[u8]) -> WasmOutput {
    finish(parse(request).and_then(lint_request))
}

fn lint_request(request: LintRequest) -> Result<Vec<u8>, Failure> {
    check_input("input", request.input.as_bytes())?;
    let name = request.format.as_deref().unwrap_or("json");
    let format = DiagnosticFormat::parse(name).ok_or_else(|| {
        invalid(format!(
            "unknown lint format \"{name}\". The formats are json, sarif and human."
        ))
    })?;
    let document = Document {
        input: request.input.as_bytes(),
        from: format_name(request.from.as_deref()),
    };
    let mut context = sandboxed_context(CompatMode::Native, None);
    let loaded = read(&document, false, false, &mut context)?;
    // The sandbox has no files, so the check of linked files stays off.
    let options = LintOptions::default();
    let findings = lint_document(
        &loaded.document,
        loaded.text.as_deref(),
        &options,
        &mut context,
    );
    drop_deep(loaded.document);
    let sources = context.source_map();
    let text = match format {
        DiagnosticFormat::Human => render_human(&findings, sources, false),
        DiagnosticFormat::Json => render_json(&findings, sources),
        DiagnosticFormat::Sarif => render_sarif(&findings, sources, weavon::WEAVON_VERSION),
    };
    Ok(text.into_bytes())
}
