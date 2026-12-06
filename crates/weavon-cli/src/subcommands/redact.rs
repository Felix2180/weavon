//! Redacts a document and writes a report with counts.

#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use weavon::ast::SortCold as _;

use weavon::ast::json::JsonWriter;
use weavon::ast::{Block, Inline, MetaValue, Pandoc, walk};
use weavon::redact::{
    RedactOptions, RedactProfile, RedactReport, RedactionLeak, RedactionVerifier,
    image_metadata_leaks, redact_document_with_tokens, scrub_image_metadata,
};
use weavon::{
    CompatMode, ConfiguredNativeHost, Context, Error, Extension, FormatSpec, MediaItem,
    NetworkPolicy, ReaderOptions, Result, Writer, WriterOptions, formats,
};
use weavon_archive::media::{
    base64_encode, decode_data_uri, decode_percent_bytes, mime_from_extension,
};
use weavon_archive::xml::{self, XmlElement, XmlLimits, XmlNode, XmlOptions};
use weavon_archive::zip::{Archive, ArchiveLimits, ArchiveWriter};

use super::args::{Arg, Args};
use super::document::{LoadOptions, load_bytes, note, read_bytes, write_output};

const OPTIONS: &str = "from to output profile scrub-metadata term terms-file ignore-case case-insensitive pattern replacement typed-placeholders report dry-run verify";

/// Structured result of an independent post-write redaction verification pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationReport {
    /// Target format that was verified (e.g. `pdf`, `docx`, `markdown`, `html`).
    pub format: String,
    /// `true` iff zero sensitive tokens or forbidden metadata/revision leaks survived.
    pub passed: bool,
    /// Verification layers executed.
    pub checks: Vec<String>,
    /// Exact leak locations and categories found (never echoes sensitive text).
    pub leaks: Vec<RedactionLeak>,
}

impl VerificationReport {
    /// Formats a human-readable verification summary.
    pub fn format_human(&self) -> String {
        let mut out = String::new();
        let status = if self.passed { "PASS" } else { "FAIL" };
        let _ = writeln!(
            out,
            "Verification: {status} (format: {}, {} leak(s), {} check(s))",
            self.format,
            self.leaks.len(),
            self.checks.len()
        );
        for leak in &self.leaks {
            let _ = writeln!(
                out,
                "  - [{}] {}: {}",
                leak.category, leak.location, leak.detail
            );
        }
        out
    }
}

#[inline(never)]
pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let mut args = Args::new("redact", OPTIONS, arguments);
    let mut rule = RedactOptions::default();
    let mut read = LoadOptions::default();
    let (mut input, mut output, mut to) = (None, None, None);
    let mut report_format = None;
    let mut dry_run = false;
    let mut verify = false;
    let mut context = Context::new(Box::new(ConfiguredNativeHost::new(NetworkPolicy::Disabled)));
    context.set_compat_mode(CompatMode::Native);
    context.limits.max_nesting_depth = crate::CLI_MAX_NESTING_DEPTH;
    while let Some(arg) = args.next_arg() {
        match arg {
            Arg::Positional(path) if input.is_none() => input = Some(path),
            Arg::Positional(path) => return Err(args.extra(&path)),
            Arg::Option(name, value) => match name.as_str() {
                "-f" | "--from" => read.from = Some(args.value(&name, value)?),
                "-t" | "--to" => to = Some(args.value(&name, value)?),
                "-o" | "--output" => output = Some(args.value(&name, value)?),
                "--profile" => {
                    rule.profile = match args.value(&name, value)?.as_str() {
                        "pii" => RedactProfile::Pii,
                        "secrets" => RedactProfile::Secrets,
                        "metadata" => RedactProfile::Metadata,
                        "all" | "full" => RedactProfile::All,
                        _ => {
                            return Err(crate::opt_err(
                                "Use pii, secrets, metadata or all with --profile.",
                            ));
                        }
                    };
                }
                "--term" => rule.terms.push(args.value(&name, value)?),
                "--terms-file" => {
                    let path = args.value(&name, value)?;
                    if path == "-" {
                        return Err(crate::opt_err("Specify a file path for --terms-file."));
                    }
                    let bytes = read_bytes(Some(&path), &mut context)?;
                    let terms = std::str::from_utf8(&bytes)
                        .map_err(|_| crate::opt_err("The terms file must use UTF-8."))?;
                    rule.terms.extend(
                        terms
                            .trim_start_matches('\u{feff}')
                            .lines()
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned),
                    );
                }
                "--pattern" => rule.patterns.push(args.value(&name, value)?),
                "--replacement" => rule.replacement = Some(args.value(&name, value)?),
                "--report" => {
                    report_format = Some(match args.value(&name, value)?.as_str() {
                        "text" => false,
                        "json" => true,
                        _ => return Err(crate::opt_err("Use text or json with --report.")),
                    });
                }
                "--ignore-case"
                | "--case-insensitive"
                | "--typed-placeholders"
                | "--dry-run"
                | "--scrub-metadata"
                | "--verify" => {
                    args.flag(&name, value)?;
                    match name.as_str() {
                        "--ignore-case" | "--case-insensitive" => rule.case_insensitive = true,
                        "--typed-placeholders" => rule.typed_placeholders = true,
                        "--scrub-metadata" => rule.scrub_metadata = true,
                        "--verify" => verify = true,
                        _ => dry_run = true,
                    }
                }
                _ => return Err(args.unknown(&name)),
            },
        }
    }
    if dry_run && verify {
        return Err(crate::opt_err(
            "--verify cannot be combined with --dry-run because no output is written.",
        ));
    }
    let input = input.ok_or_else(|| crate::opt_err("Specify an input for redact."))?;
    let input_bytes = read_bytes(Some(&input), &mut context)?;
    let input_name = if input == "-" { "" } else { input.as_str() };
    let (extra_tokens, extra_metadata) = if verify {
        harvest_input_sensitive_artifacts(&input_bytes)
    } else {
        (Vec::new(), Vec::new())
    };
    let mut doc = load_bytes(&input_bytes, input_name, &read, &mut context)?.doc;
    load_images(&mut doc, &input, &mut context);
    let mut outcome = redact_document_with_tokens(&mut doc, &mut context.media, &rule)?;
    outcome.redacted_tokens.extend(extra_tokens);
    outcome.removed_metadata_values.extend(extra_metadata);
    let report = &outcome.report;
    if report.skipped_images != 0 && report_format != Some(true) {
        note(&format!(
            "Warning: Omitted {} malformed images during redaction.",
            report.skipped_images
        ));
    }
    if dry_run {
        write_output(
            None,
            report_text(report, None, report_format.unwrap_or(false)).as_bytes(),
        )?;
        return Ok(0);
    }
    let format = to
        .as_deref()
        .or_else(|| {
            output
                .as_deref()
                .and_then(crate::convert::format_from_extension)
        })
        .unwrap_or("markdown");
    let mode = CompatMode::Native;
    let spec = FormatSpec::parse(format);
    let scrubs_metadata =
        rule.scrub_metadata || matches!(rule.profile, RedactProfile::Metadata | RedactProfile::All);
    let bytes = if spec.name == "pdf" {
        if scrubs_metadata {
            // PDF/UA-1 and PDF/A-2u fallback title synthesis can copy the first
            // heading into Info /Title and XMP dc:title. Claim only PDF/A-2u
            // and suppress fallback title synthesis so scrubbed metadata stays empty.
            let mut options = WriterOptions::default();
            options
                .variables
                .insert("pdf-standard", weavon_templates::Val::text("a-2u"));
            options
                .variables
                .insert("weavon-suppress-title", weavon_templates::Val::text("true"));
            weavon_pdf::write_embedded_pdf_from_writer_options(&doc, &options, &mut context)?
        } else {
            weavon_pdf::write_embedded_pdf(
                &doc,
                &weavon_pdf::EmbeddedPdfOptions::default(),
                &mut context,
            )?
        }
    } else {
        if matches!(
            spec.name.as_str(),
            "markdown" | "html" | "html4" | "html5" | "commonmark" | "gfm"
        ) {
            embed_images(&mut doc, &context);
        }
        let writer = formats::writer_with_mode(&spec.name, mode)
            .ok_or_else(|| Error::UnknownWriter(spec.name.clone()))?;
        let mut options = WriterOptions::default();
        options.extensions = spec.extensions_with_mode(mode)?;
        options.wrap_text = weavon::WrapOption::WrapNone;
        let body = match writer.write(&doc, &options, &mut context)? {
            weavon::Output::Text(text) => {
                let mut text = text.into_string();
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                }
                text.into_bytes()
            }
            weavon::Output::Binary(bytes) => bytes,
        };
        if spec.name == "docx" {
            deep_scrub_docx(&body, scrubs_metadata)?
        } else if matches!(
            spec.name.as_str(),
            "markdown" | "commonmark" | "commonmark_x" | "gfm"
        ) && options.extensions.contains(Extension::YamlMetadataBlock)
            && !doc.meta.0.is_empty()
        {
            let mut fields = JsonWriter::pretty(2);
            fields.try_object(|out| {
                for (key, value) in &doc.meta.0 {
                    out.try_field(key, |out| {
                        write_metadata(out, value, &writer, &options, &mut context)
                    })?;
                }
                Ok::<_, Error>(())
            })?;
            // JSON flow mappings are valid YAML and quote every key and string.
            let mut front_matter =
                weavon_data::concat3("---\n", fields.as_str(), "\n---\n\n").into_bytes();
            front_matter.extend(body);
            front_matter
        } else {
            body
        }
    };
    let verification = if verify {
        let output_file = output.as_deref().filter(|path| *path != "-");
        if let Some(path) = output_file {
            let mut staged = write_staged_temp_file(path, &bytes)?;
            let staged_bytes = std::fs::read(staged.path())
                .map_err(|e| weavon::error::io_error(path, "withBinaryFile", &e))?;
            let ver = verify_redacted_output(
                &staged_bytes,
                &spec.name,
                &rule,
                &outcome.redacted_tokens,
                &outcome.removed_metadata_values,
            )?;
            if ver.passed {
                staged.publish(path)?;
            }
            Some(ver)
        } else {
            let ver = verify_redacted_output(
                &bytes,
                &spec.name,
                &rule,
                &outcome.redacted_tokens,
                &outcome.removed_metadata_values,
            )?;
            if ver.passed {
                write_output(None, &bytes)?;
            }
            Some(ver)
        }
    } else {
        write_output(output.as_deref(), &bytes)?;
        None
    };

    if let Some(json) = report_format {
        let text = report_text(report, verification.as_ref(), json);
        if output.as_deref().is_some_and(|path| path != "-") {
            write_output(None, text.as_bytes())?;
        } else {
            std::io::stderr()
                .write_all(text.as_bytes())
                .map_err(|e| weavon::error::io_error("<stderr>", "hPutStr", &e))?;
        }
    } else if let Some(ver) = &verification {
        let text = ver.format_human();
        if output.as_deref().is_some_and(|path| path != "-") && ver.passed {
            write_output(None, text.as_bytes())?;
        } else {
            std::io::stderr()
                .write_all(text.as_bytes())
                .map_err(|e| weavon::error::io_error("<stderr>", "hPutStr", &e))?;
        }
    }

    if verification.as_ref().is_some_and(|ver| !ver.passed) {
        return Ok(1);
    }
    Ok(0)
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Private staged temporary file next to the target output path.
/// Automatically deleted on drop unless explicitly published via [`Self::publish`].
struct StagedOutput {
    path: Option<PathBuf>,
}

impl StagedOutput {
    fn path(&self) -> &Path {
        self.path.as_deref().unwrap_or_else(|| Path::new(""))
    }

    fn publish(&mut self, dest: &str) -> Result<()> {
        let Some(temp) = self.path.as_ref() else {
            return Ok(());
        };
        std::fs::rename(temp, dest).map_err(|e| weavon::error::io_error(dest, "renameFile", &e))?;
        self.path = None;
        Ok(())
    }
}

impl Drop for StagedOutput {
    fn drop(&mut self) {
        if let Some(temp) = self.path.take() {
            let _ = std::fs::remove_file(temp);
        }
    }
}

fn write_staged_temp_file(dest: &str, bytes: &[u8]) -> Result<StagedOutput> {
    let dest_path = Path::new(dest);
    let parent = dest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if parent != Path::new(".") {
        std::fs::create_dir_all(parent).map_err(|e| {
            weavon::error::io_error(&parent.to_string_lossy(), "createDirectory", &e)
        })?;
    }
    let pid = std::process::id();
    for _ in 0..128 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".weavon-redact-verify-{pid}-{seq}.tmp"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        match opts.open(&candidate) {
            Ok(mut file) => {
                let staged = StagedOutput {
                    path: Some(candidate),
                };
                file.write_all(bytes)
                    .and_then(|()| file.flush())
                    .map_err(|e| weavon::error::io_error(dest, "withFile", &e))?;
                return Ok(staged);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(weavon::error::io_error(dest, "withFile", &err)),
        }
    }
    Err(crate::app_err(
        "Could not create a unique temporary staging file for redact --verify.",
    ))
}

fn write_metadata(
    out: &mut JsonWriter,
    value: &MetaValue,
    writer: &Writer,
    options: &WriterOptions,
    context: &mut Context,
) -> Result<()> {
    let blocks = match value {
        MetaValue::MetaMap(map) => {
            out.try_object(|out| {
                for (key, value) in map {
                    out.try_field(key, |out| {
                        write_metadata(out, value, writer, options, context)
                    })?;
                }
                Ok::<_, Error>(())
            })?;
            return Ok(());
        }
        MetaValue::MetaList(list) => {
            out.try_array(|out| {
                for value in list {
                    out.try_item(|out| write_metadata(out, value, writer, options, context))?;
                }
                Ok::<_, Error>(())
            })?;
            return Ok(());
        }
        MetaValue::MetaBool(value) => {
            out.bool(*value);
            return Ok(());
        }
        MetaValue::MetaString(text) => {
            out.str(text);
            return Ok(());
        }
        MetaValue::MetaBlocks(blocks) => blocks.clone(),
        MetaValue::MetaInlines(inlines) => vec![Block::Plain(inlines.clone())],
    };
    let doc = Pandoc {
        blocks,
        ..Pandoc::default()
    };
    let bytes = writer.write(&doc, options, context)?.into_bytes();
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| crate::app_err("The Markdown writer returned invalid UTF-8."))?;
    out.str(if matches!(value, MetaValue::MetaInlines(_)) {
        text.trim_end_matches('\n')
    } else {
        text
    });
    Ok(())
}

fn load_images(doc: &mut Pandoc, input: &str, context: &mut Context) {
    let base = Path::new(input)
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()
        .ok();
    let mut total: u64 = context
        .media
        .iter()
        .map(|(_, item)| item.contents.len() as u64)
        .sum();
    let mut names = HashMap::new();
    let mut index = 0;
    walk::walk_inlines_mut(doc, |inline| {
        let Inline::Image(image) = inline else { return };
        let url = &mut image.2.url;
        if let Some(name) = names.get(url) {
            *url = weavon::Text::clone(name);
            return;
        }
        if context.media.get(url).is_some() {
            return;
        }
        if let Some(path) = url.strip_prefix("./")
            && context.media.get(path).is_some()
        {
            *url = path.into();
            return;
        }
        if crate::convert::is_http_url(url) {
            return;
        }
        let max = context
            .limits
            .max_archive_size
            .saturating_sub(total)
            .min(context.limits.max_resource_size);
        let item = if url.starts_with("data:") {
            decode_data_uri(url, max)
                .and_then(|(mime, bytes)| image_extension(&mime).map(|ext| (mime, ext, bytes)))
        } else {
            base.as_deref()
                .and_then(|base| read_local_image(base, url, max, context))
        };
        if let Some((mime, ext, contents)) = item {
            total += contents.len() as u64;
            let key: weavon::Text = loop {
                index += 1;
                let name = format!("media/redacted-{index}.{ext}");
                if context.media.get(&name).is_none() {
                    break name.into();
                }
            };
            context.media.insert(
                key.clone(),
                MediaItem {
                    mime_type: mime.into(),
                    contents,
                },
            );
            names.insert(url.clone(), key.clone());
            *url = key;
        } else {
            // Do not pass an unchecked path to a writer that loads image files.
            *inline = Inline::span(std::mem::take(&mut image.0), std::mem::take(&mut image.1));
        }
    });
}

fn image_extension(mime: &str) -> Option<&'static str> {
    match mime {
        "image/jpeg" => Some("jpg"),
        "image/png" => Some("png"),
        "image/gif" => Some("gif"),
        _ => None,
    }
}

fn read_local_image(
    base: &Path,
    url: &str,
    max: u64,
    context: &mut Context,
) -> Option<(String, &'static str, Vec<u8>)> {
    let decoded = String::from_utf8(decode_percent_bytes(url, url.len())?).ok()?;
    let relative = Path::new(&decoded);
    if relative.has_root() || decoded.contains([':', '\\']) {
        return None;
    }
    let mime = mime_from_extension(&decoded)?;
    let ext = image_extension(mime)?;
    let path = base.join(relative).canonicalize().ok()?;
    if path == base || !path.starts_with(base) || !path.is_file() {
        return None;
    }
    let limit = usize::try_from(max).unwrap_or(usize::MAX);
    let bytes = context
        .host()
        .read_file_limited(path.to_str()?, limit)
        .ok()?;
    Some((mime.to_owned(), ext, bytes))
}

fn embed_images(doc: &mut Pandoc, context: &Context) {
    walk::walk_inlines_mut(doc, |inline| {
        if let Inline::Image(image) = inline
            && let Some(item) = context.media.get(&image.2.url)
            && item.mime_type.starts_with("image/")
            && item
                .mime_type
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/+.-".contains(&b))
        {
            image.2.url = format!(
                "data:{};base64,{}",
                item.mime_type,
                base64_encode(&item.contents)
            )
            .into();
        }
    });
}

fn report_text(
    report: &RedactReport,
    verification: Option<&VerificationReport>,
    json: bool,
) -> String {
    let mut text = if json {
        let mut out = JsonWriter::new();
        out.object(|w| {
            w.field("counts", |w| {
                w.object(|w| {
                    for (key, count) in &report.counts {
                        w.field_usize(&key.to_ascii_lowercase(), *count);
                    }
                });
            });
            w.field("metadata_keys", |w| {
                w.array(|w| {
                    for key in &report.metadata_keys {
                        w.item_str(key);
                    }
                });
            });
            w.field_usize("exif_images", report.exif_images);
            w.field_usize("other_scrubbed_images", report.other_scrubbed_images);
            w.field_usize("skipped_images", report.skipped_images);
            if report.skipped_images != 0 {
                w.field_str("warning", "Omitted malformed images during redaction.");
            }
            w.field_usize("comments", report.comments);
            if let Some(ver) = verification {
                w.field("verification", |w| {
                    w.object(|w| {
                        w.field_bool("passed", ver.passed);
                        w.field_str("format", &ver.format);
                        w.field("checks", |w| {
                            w.array(|w| {
                                for check in &ver.checks {
                                    w.item_str(check);
                                }
                            });
                        });
                        w.field("leaks", |w| {
                            w.array(|w| {
                                for leak in &ver.leaks {
                                    w.item(|w| {
                                        w.object(|w| {
                                            w.field_str("location", &leak.location);
                                            w.field_str("category", &leak.category);
                                            w.field_str("detail", &leak.detail);
                                        });
                                    });
                                }
                            });
                        });
                    });
                });
            }
        });
        out.into_string()
    } else {
        let mut text = String::new();
        for (key, count) in &report.counts {
            let _ = writeln!(text, "{key} {count}");
        }
        let _ = writeln!(text, "Metadata keys {}", report.metadata_keys.len());
        let _ = writeln!(text, "JPEG images {}", report.exif_images);
        let _ = writeln!(text, "PNG and GIF images {}", report.other_scrubbed_images);
        let _ = writeln!(text, "Omitted malformed images {}", report.skipped_images);
        let _ = write!(text, "Comments and change markers {}", report.comments);
        if let Some(ver) = verification {
            text.push('\n');
            text.push_str(ver.format_human().trim_end_matches('\n'));
        }
        text
    };
    text.push('\n');
    text
}

const WML_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const WML_STRICT_NS: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const CP_NS: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const EP_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";
const EP_STRICT_NS: &str = "http://purl.oclc.org/ooxml/officeDocument/extendedProperties";

const WML_STRIP_ELEMENTS: &str = "del delText moveFrom rPrChange pPrChange tblPrChange trPrChange tcPrChange sectPrChange numberingChange commentRangeStart commentRangeEnd commentReference comment";

const WML_UNWRAP_ELEMENTS: &str = "ins moveTo";

const WML_FORBIDDEN_REVISIONS: &str = "ins del delText moveFrom moveTo rPrChange pPrChange tblPrChange trPrChange tcPrChange sectPrChange numberingChange";

const WML_FORBIDDEN_COMMENTS: &str = "comment commentRangeStart commentRangeEnd commentReference";

fn is_wml_element(elem: &XmlElement, locals: &str) -> bool {
    if !locals
        .split_ascii_whitespace()
        .any(|n| n == elem.name.local)
    {
        return false;
    }
    match elem.name.ns.as_deref() {
        Some(ns) => ns == WML_NS || ns == WML_STRICT_NS,
        None => elem.name.prefix.as_deref() == Some("w"),
    }
}

fn is_ns_element(
    elem: &XmlElement,
    uris: &[&str],
    fallback_prefix: Option<&str>,
    locals: &[&str],
) -> bool {
    if !locals.contains(&elem.name.local.as_str()) {
        return false;
    }
    match elem.name.ns.as_deref() {
        Some(ns) => uris.contains(&ns),
        None => fallback_prefix.is_none() || elem.name.prefix.as_deref() == fallback_prefix,
    }
}

/// Decodes XML/HTML/text bytes supporting UTF-8 (with optional BOM) and
/// UTF-16LE / UTF-16BE (with BOM or standard XML declaration byte patterns).
fn decode_xml_bytes(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return std::str::from_utf8(rest).ok().map(str::to_owned);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16_bytes(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16_bytes(rest, false);
    }
    if bytes.len() >= 4 && bytes.len().is_multiple_of(2) {
        if bytes.starts_with(b"<\0?\0") || bytes.starts_with(b"<\0") {
            return decode_utf16_bytes(bytes, true);
        }
        if bytes.starts_with(b"\0<\0?") || bytes.starts_with(b"\0<") {
            return decode_utf16_bytes(bytes, false);
        }
    }
    std::str::from_utf8(bytes).ok().map(str::to_owned)
}

fn decode_utf16_bytes(bytes: &[u8], little_endian: bool) -> Option<String> {
    let (chunks, remainder) = bytes.as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    let units = chunks.iter().map(|&pair| {
        if little_endian {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        }
    });
    let mut out = String::with_capacity(chunks.len());
    for ch in char::decode_utf16(units) {
        out.push(ch.ok()?);
    }
    Some(out)
}

/// Harvests sensitive deleted text, comments, and author/creator metadata from
/// the raw input archive or PDF so `--verify` can prove none of it survived
/// into the written output.
fn harvest_input_sensitive_artifacts(bytes: &[u8]) -> (Vec<String>, Vec<String>) {
    let mut tokens: HashSet<String> = HashSet::new();
    let mut meta_vals: HashSet<String> = HashSet::new();
    if bytes.starts_with(b"PK\x03\x04")
        && let Ok(mut archive) = Archive::open(bytes, ArchiveLimits::default())
    {
        let names: Vec<String> = archive
            .entry_names()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let limits = XmlLimits::default();
        for name in names {
            let Ok(Some(data)) = archive.read(&name) else {
                continue;
            };
            let Some(xml_text) = decode_xml_bytes(&data) else {
                continue;
            };
            let Ok(doc) = xml::parse(&xml_text, &limits, XmlOptions::default()) else {
                continue;
            };
            if name == "word/document.xml"
                || name.starts_with("word/header")
                || name.starts_with("word/footer")
                || name == "word/footnotes.xml"
                || name == "word/endnotes.xml"
            {
                walk_xml_elements(&doc.root, |elem| {
                    if is_wml_element(elem, "delText") {
                        let text = elem.all_text();
                        let trimmed = text.trim();
                        if trimmed.len() >= 3 {
                            tokens.insert(trimmed.to_owned());
                        }
                    }
                });
            } else if name == "word/comments.xml" {
                walk_xml_elements(&doc.root, |elem| {
                    if is_wml_element(elem, "comment") {
                        let text = elem.all_text();
                        let trimmed = text.trim();
                        if trimmed.len() >= 3 {
                            tokens.insert(trimmed.to_owned());
                        }
                    }
                });
            } else if name == "docProps/core.xml" {
                walk_xml_elements(&doc.root, |elem| {
                    let is_meta = is_ns_element(
                        elem,
                        &[DC_NS],
                        Some("dc"),
                        &["creator", "subject", "description"],
                    ) || is_ns_element(
                        elem,
                        &[CP_NS],
                        Some("cp"),
                        &["lastModifiedBy", "keywords"],
                    );
                    if is_meta {
                        let text = elem.all_text();
                        let trimmed = text.trim();
                        if trimmed.len() >= 3 {
                            meta_vals.insert(trimmed.to_owned());
                        }
                    }
                });
            } else if name == "docProps/app.xml" {
                walk_xml_elements(&doc.root, |elem| {
                    if is_ns_element(elem, &[EP_NS, EP_STRICT_NS], None, &["Company", "Manager"]) {
                        let text = elem.all_text();
                        let trimmed = text.trim();
                        if trimmed.len() >= 3 {
                            meta_vals.insert(trimmed.to_owned());
                        }
                    }
                });
            }
        }
    } else if bytes.starts_with(b"%PDF-")
        && let Ok(surface) = weavon_pdf::extract_pdf_audit_surface(bytes)
    {
        for (key, value) in surface.info_entries {
            if matches!(key.as_str(), "Author" | "Subject" | "Keywords") && value.trim().len() >= 3
            {
                meta_vals.insert(value.trim().to_owned());
            }
        }
    }
    let mut tokens: Vec<String> = tokens.into_iter().collect();
    tokens.sort_cold();
    let mut meta_vals: Vec<String> = meta_vals.into_iter().collect();
    meta_vals.sort_cold();
    (tokens, meta_vals)
}

/// Deep-scrubs a written DOCX ZIP archive in memory:
/// - strips all WordprocessingML `<del>`, `<delText>`, `<moveFrom>`, `<rPrChange>`, `<pPrChange>`,
///   and comment range/reference elements using bounded namespace-aware XML parsing;
/// - unwraps `<ins>` and `<moveTo>` revision markers;
/// - clears `word/comments.xml` and removes extended comment parts;
/// - scrubs author/creator/lastModifiedBy/company/manager metadata in `docProps/core.xml`,
///   `docProps/app.xml`, and `docProps/custom.xml` when `scrubs_metadata` is enabled;
/// - strips EXIF/XMP/comment metadata from every embedded JPEG/PNG/GIF under `word/media/`.
pub fn deep_scrub_docx(bytes: &[u8], scrubs_metadata: bool) -> Result<Vec<u8>> {
    let mut archive = Archive::open(bytes, ArchiveLimits::default()).map_err(|err| {
        crate::app_err_fmt(format_args!(
            "Cannot open DOCX archive for deep scrub: {err}"
        ))
    })?;
    let names: Vec<String> = archive
        .entry_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut writer = ArchiveWriter::new();
    for name in names {
        if matches!(
            name.as_str(),
            "word/commentsExtended.xml" | "word/commentsIds.xml" | "word/commentsExtensible.xml"
        ) {
            continue;
        }
        let Some(data) = archive.read(&name).map_err(|err| {
            crate::app_err_fmt(format_args!("Cannot read DOCX entry {name}: {err}"))
        })?
        else {
            continue;
        };
        let out_bytes = if name == "word/comments.xml" {
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                r#"<w:comments xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" />"#
            )
            .as_bytes()
            .to_vec()
        } else if scrubs_metadata && name == "docProps/core.xml" {
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                r#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" "#,
                r#"xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" "#,
                r#"xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">"#,
                r#"<dc:title></dc:title><dc:creator></dc:creator><cp:keywords></cp:keywords></cp:coreProperties>"#
            )
            .as_bytes()
            .to_vec()
        } else if scrubs_metadata && name == "docProps/app.xml" {
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                r#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" />"#
            )
            .as_bytes()
            .to_vec()
        } else if scrubs_metadata && name == "docProps/custom.xml" {
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                r#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties" "#,
                r#"xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes" />"#
            )
            .as_bytes()
            .to_vec()
        } else if name == "word/document.xml"
            || name.starts_with("word/header")
            || name.starts_with("word/footer")
            || name == "word/footnotes.xml"
            || name == "word/endnotes.xml"
        {
            let xml_text = decode_xml_bytes(&data).ok_or_else(|| {
                crate::app_err_fmt(format_args!(
                    "DOCX XML part {name} is not valid UTF-8 or UTF-16."
                ))
            })?;
            scrub_docx_body_xml(&xml_text)?.into_bytes()
        } else if name.starts_with("word/media/") {
            scrub_image_metadata(&data).unwrap_or(data)
        } else {
            data
        };
        writer.write_deflated(&name, &out_bytes).map_err(|err| {
            crate::app_err_fmt(format_args!("Cannot write DOCX entry {name}: {err}"))
        })?;
    }
    writer.finish().map_err(|err| {
        crate::app_err_fmt(format_args!("Cannot finalize scrubbed DOCX archive: {err}"))
    })
}

fn scrub_docx_body_xml(xml_text: &str) -> Result<String> {
    let mut doc =
        xml::parse(xml_text, &XmlLimits::default(), XmlOptions::default()).map_err(|err| {
            crate::app_err_fmt(format_args!("Cannot parse DOCX XML for scrubbing: {err}"))
        })?;
    scrub_wml_element_tree(&mut doc.root);
    let mut out = String::with_capacity(xml_text.len() + 64);
    out.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#);
    doc.root.write_to(&mut out);
    Ok(out)
}

/// Iteratively strips deleted/comment WML elements and unwraps insertion/moveTo
/// markers without recursion on tree depth.
fn scrub_wml_element_tree(root: &mut XmlElement) {
    struct Frame {
        elem: XmlElement,
        next_child: usize,
        out_children: Vec<XmlNode>,
    }

    let root_taken = std::mem::replace(
        root,
        XmlElement {
            name: root.name.clone(),
            attrs: Vec::new(),
            ns_decls: Vec::new(),
            children: Vec::new(),
        },
    );
    let mut frames = vec![Frame {
        elem: root_taken,
        next_child: 0,
        out_children: Vec::new(),
    }];

    while let Some(frame) = frames.last_mut() {
        if frame.next_child < frame.elem.children.len() {
            let idx = frame.next_child;
            frame.next_child += 1;
            let node = std::mem::replace(&mut frame.elem.children[idx], XmlNode::Text("".into()));
            match node {
                XmlNode::Text(t) => frame.out_children.push(XmlNode::Text(t)),
                XmlNode::Element(mut child) => {
                    if is_wml_element(&child, WML_STRIP_ELEMENTS) {
                        continue;
                    }
                    if is_wml_element(&child, WML_UNWRAP_ELEMENTS) {
                        // Propagate any xmlns declarations on the unwrapped element onto its
                        // child elements so namespace bindings stay intact.
                        if !child.ns_decls.is_empty() {
                            for grand in &mut child.children {
                                if let XmlNode::Element(gel) = grand {
                                    for decl in &child.ns_decls {
                                        if !gel.ns_decls.iter().any(|(p, _)| *p == decl.0) {
                                            gel.ns_decls.push(decl.clone());
                                        }
                                    }
                                }
                            }
                        }
                        // Splice unwrapped children directly into the current frame's remaining queue.
                        let rest = frame.elem.children.split_off(frame.next_child);
                        frame.elem.children.extend(child.children);
                        frame.elem.children.extend(rest);
                        continue;
                    }
                    frames.push(Frame {
                        elem: child,
                        next_child: 0,
                        out_children: Vec::new(),
                    });
                }
            }
        } else {
            let Some(mut finished) = frames.pop() else {
                break;
            };
            finished.elem.children = finished.out_children;
            if let Some(parent) = frames.last_mut() {
                parent.out_children.push(XmlNode::Element(finished.elem));
            } else {
                *root = finished.elem;
            }
        }
    }
}

/// Independently re-reads and verifies written output bytes against the active
/// [`RedactOptions`], redacted literal tokens, stripped metadata values,
/// Word revision/comment/metadata rules, PDF text/stream/ActualText/Alt/Info/XMP/URI
/// surfaces, and embedded image metadata chunks.
pub fn verify_redacted_output(
    written_bytes: &[u8],
    format: &str,
    options: &RedactOptions,
    redacted_tokens: &[String],
    removed_metadata: &[String],
) -> Result<VerificationReport> {
    let mut verifier = RedactionVerifier::new(options, redacted_tokens, removed_metadata)?;
    let mut leaks = Vec::new();
    let mut checks = Vec::new();

    if format == "pdf" || written_bytes.starts_with(b"%PDF-") {
        verify_pdf(written_bytes, &mut verifier, &mut checks, &mut leaks)?;
    } else if matches!(format, "docx" | "epub" | "odt") || written_bytes.starts_with(b"PK\x03\x04")
    {
        verify_zip_container(
            written_bytes,
            format,
            &mut verifier,
            &mut checks,
            &mut leaks,
        )?;
    } else {
        verify_text_output(
            written_bytes,
            format,
            &mut verifier,
            &mut checks,
            &mut leaks,
        );
    }

    let passed = leaks.is_empty() && !verifier.budget_exceeded();
    Ok(VerificationReport {
        format: format.to_owned(),
        passed,
        checks,
        leaks,
    })
}

fn verify_pdf(
    bytes: &[u8],
    verifier: &mut RedactionVerifier,
    checks: &mut Vec<String>,
    leaks: &mut Vec<RedactionLeak>,
) -> Result<()> {
    checks.push("pdf.reader_ast".to_owned());
    let mut ctx = Context::pure();
    let doc = weavon_pdf::read_pdf(bytes, &ReaderOptions::default(), &mut ctx)?;
    for diag in ctx.diagnostics() {
        if diag.code == weavon_pdf::STREAM_SKIPPED_DIAGNOSTIC_CODE
            || diag.code == weavon_pdf::PAGE_TRUNCATED_DIAGNOSTIC_CODE
        {
            leaks.push(RedactionLeak {
                location: "pdf:reader_ast".to_owned(),
                category: "AUDIT_INCOMPLETE".to_owned(),
                detail: diag.message.clone(),
            });
        }
    }
    let ast_text = weavon::shared::stringify_blocks(&doc.blocks);
    verifier.scan_text("pdf:reader_ast", &ast_text, leaks);

    checks.push("pdf.audit_surface".to_owned());
    let surface = weavon_pdf::extract_pdf_audit_surface(bytes)?;
    for reason in &surface.incomplete_reasons {
        leaks.push(RedactionLeak {
            location: "pdf:audit".to_owned(),
            category: "AUDIT_INCOMPLETE".to_owned(),
            detail: reason.clone(),
        });
    }
    for (page, text) in &surface.page_texts {
        verifier.scan_text(&format!("pdf:page-{page}:text"), text, leaks);
    }
    for (page, stream) in &surface.raw_stream_texts {
        verifier.scan_text(&format!("pdf:page-{page}:stream"), stream, leaks);
    }
    for (loc, val) in &surface.actual_texts {
        verifier.scan_text(loc, val, leaks);
    }
    for (loc, val) in &surface.alt_texts {
        verifier.scan_text(loc, val, leaks);
    }
    for (loc, val) in &surface.link_uris {
        verifier.scan_text(loc, val, leaks);
    }
    for (key, val) in &surface.info_entries {
        let loc = weavon_data::concat2("pdf:info:/", key);
        verifier.scan_metadata_text(&loc, val, leaks);
        if verifier.scrubs_metadata()
            && matches!(key.as_str(), "Title" | "Author" | "Subject" | "Keywords")
            && !val.trim().is_empty()
        {
            leaks.push(RedactionLeak {
                location: loc,
                category: "PDF_METADATA".to_owned(),
                detail: format!(
                    "PDF /Info /{key} must be empty when metadata scrubbing is enabled."
                ),
            });
        }
    }
    if let Some(xmp) = &surface.xmp_metadata {
        scan_xmp_metadata("pdf:xmp", xmp, true, verifier, leaks);
    }
    for (loc, xmp) in &surface.extra_xmp {
        scan_xmp_metadata(loc, xmp, false, verifier, leaks);
    }
    checks.push("pdf.embedded_images".to_owned());
    for (loc, img_bytes) in &surface.embedded_jpegs {
        for finding in image_metadata_leaks(img_bytes) {
            leaks.push(RedactionLeak {
                location: loc.clone(),
                category: "IMAGE_METADATA".to_owned(),
                detail: finding,
            });
        }
    }
    Ok(())
}

fn scan_xmp_metadata(
    loc: &str,
    xmp: &str,
    check_creator_scrubbed: bool,
    verifier: &mut RedactionVerifier,
    leaks: &mut Vec<RedactionLeak>,
) {
    let decoded = decode_html_and_xml_entities(&unwrap_cdata_markers(xmp));
    verifier.scan_metadata_text(loc, &decoded, leaks);
    for comment in extract_xml_comments(xmp) {
        verifier.scan_metadata_text(&weavon_data::concat2(loc, ":comment"), &comment, leaks);
    }
    if let Ok(doc) = xml::parse(xmp, &XmlLimits::default(), XmlOptions::default()) {
        let dom_text = collect_xml_dom_text_and_attrs(&doc.root);
        verifier.scan_metadata_text(loc, &dom_text, leaks);
        if check_creator_scrubbed && verifier.scrubs_metadata() {
            for name in ["creator", "title"] {
                let mut present = false;
                walk_xml_elements(&doc.root, |elem| {
                    if is_ns_element(elem, &[DC_NS], Some("dc"), &[name])
                        && !elem.all_text().trim().is_empty()
                    {
                        present = true;
                    }
                });
                if present {
                    leaks.push(RedactionLeak {
                        location: weavon_data::concat3(loc, ":dc:", name),
                        category: "PDF_METADATA".to_owned(),
                        detail: weavon_data::concat3(
                            "XMP <dc:",
                            name,
                            "> survived despite metadata scrubbing.",
                        ),
                    });
                }
            }
        }
    } else {
        leaks.push(RedactionLeak {
            location: loc.to_owned(),
            category: "AUDIT_INCOMPLETE".to_owned(),
            detail: "XMP metadata XML could not be parsed cleanly during verification.".to_owned(),
        });
    }
}

fn verify_zip_container(
    bytes: &[u8],
    format: &str,
    verifier: &mut RedactionVerifier,
    checks: &mut Vec<String>,
    leaks: &mut Vec<RedactionLeak>,
) -> Result<()> {
    checks.push(weavon_data::concat2(format, ".zip_parts"));
    let mut archive = Archive::open(bytes, ArchiveLimits::default()).map_err(|err| {
        crate::app_err_fmt(format_args!(
            "Cannot re-open written {format} archive: {err}"
        ))
    })?;
    let names: Vec<String> = archive
        .entry_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let is_docx = format == "docx" || names.iter().any(|n| n == "word/document.xml");
    if is_docx {
        checks.push("docx.revisions_and_comments".to_owned());
        checks.push("docx.docprops_metadata".to_owned());
    }
    checks.push(weavon_data::concat2(format, ".embedded_images"));

    let xml_limits = XmlLimits::default();
    let xml_options = XmlOptions {
        html_entities: true,
        extra_entities: None,
    };

    for name in names {
        let Some(data) = archive.read(&name).map_err(|err| {
            crate::app_err_fmt(format_args!("Cannot read {format} entry {name}: {err}"))
        })?
        else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        let is_image = lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".png")
            || lower.ends_with(".gif")
            || data.starts_with(b"\xff\xd8")
            || data.starts_with(b"\x89PNG\r\n\x1a\n")
            || data.starts_with(b"GIF");
        if is_image {
            for finding in image_metadata_leaks(&data) {
                leaks.push(RedactionLeak {
                    location: weavon_data::concat3(format, ":", &name),
                    category: "IMAGE_METADATA".to_owned(),
                    detail: finding,
                });
            }
            continue;
        }
        let is_xml_part = lower.ends_with(".xml")
            || lower.ends_with(".rels")
            || lower.ends_with(".xhtml")
            || lower.ends_with(".opf")
            || lower.ends_with(".ncx")
            || lower.ends_with(".svg");
        let is_text_part = is_xml_part
            || lower.ends_with(".html")
            || lower.ends_with(".htm")
            || lower.ends_with(".txt")
            || lower.ends_with(".css")
            || lower.ends_with(".json")
            || name == "mimetype";
        if !is_text_part {
            continue;
        }
        let loc = weavon_data::concat3(format, ":", &name);
        let Some(text) = decode_xml_bytes(&data) else {
            leaks.push(RedactionLeak {
                location: loc,
                category: "AUDIT_INCOMPLETE".to_owned(),
                detail: "Archive text/XML entry could not be decoded as UTF-8 or UTF-16."
                    .to_owned(),
            });
            continue;
        };
        let is_meta_part = name.starts_with("docProps/") || name == "meta.xml";
        let scan_surface = |verifier: &mut RedactionVerifier,
                            loc: &str,
                            content: &str,
                            leaks: &mut Vec<RedactionLeak>| {
            if is_meta_part {
                verifier.scan_metadata_text(loc, content, leaks);
            } else {
                verifier.scan_text(loc, content, leaks);
            }
        };

        for comment in extract_xml_comments(&text) {
            let decoded_comment = decode_html_and_xml_entities(&comment);
            scan_surface(
                verifier,
                &weavon_data::concat2(&loc, ":comment"),
                &decoded_comment,
                leaks,
            );
        }

        if is_xml_part {
            match xml::parse(&text, &xml_limits, xml_options) {
                Ok(doc) => {
                    if is_docx {
                        let mut seen_rev: HashSet<String> = HashSet::new();
                        let mut seen_comment: HashSet<String> = HashSet::new();
                        let mut seen_core: HashSet<String> = HashSet::new();
                        let mut seen_app: HashSet<String> = HashSet::new();
                        walk_xml_elements(&doc.root, |elem| {
                            if is_wml_element(elem, WML_FORBIDDEN_REVISIONS)
                                && seen_rev.insert(elem.name.local.to_string())
                            {
                                leaks.push(RedactionLeak {
                                    location: loc.clone(),
                                    category: "DOCX_REVISION".to_owned(),
                                    detail: format!(
                                        "Revision element <{}> survived in DOCX XML.",
                                        elem.name.local
                                    ),
                                });
                            }
                            if is_wml_element(elem, WML_FORBIDDEN_COMMENTS)
                                && seen_comment.insert(elem.name.local.to_string())
                            {
                                leaks.push(RedactionLeak {
                                    location: loc.clone(),
                                    category: "DOCX_COMMENT".to_owned(),
                                    detail: format!(
                                        "Word comment element <{}> survived in DOCX XML.",
                                        elem.name.local
                                    ),
                                });
                            }
                            if verifier.scrubs_metadata() && name == "docProps/core.xml" {
                                let is_core_meta = is_ns_element(
                                    elem,
                                    &[DC_NS],
                                    Some("dc"),
                                    &["creator", "subject", "description"],
                                ) || is_ns_element(
                                    elem,
                                    &[CP_NS],
                                    Some("cp"),
                                    &["lastModifiedBy", "keywords"],
                                );
                                if is_core_meta
                                    && !elem.all_text().trim().is_empty()
                                    && seen_core.insert(elem.name.local.to_string())
                                {
                                    leaks.push(RedactionLeak {
                                        location: weavon_data::concat3(
                                            &loc,
                                            ":",
                                            &(elem.name.local),
                                        ),
                                        category: "DOCX_METADATA".to_owned(),
                                        detail: format!(
                                            "Non-empty <{}> survived in docProps/core.xml.",
                                            elem.name.local
                                        ),
                                    });
                                }
                            }
                            if verifier.scrubs_metadata()
                                && name == "docProps/app.xml"
                                && is_ns_element(
                                    elem,
                                    &[EP_NS, EP_STRICT_NS],
                                    None,
                                    &["Company", "Manager"],
                                )
                                && !elem.all_text().trim().is_empty()
                                && seen_app.insert(elem.name.local.to_string())
                            {
                                leaks.push(RedactionLeak {
                                    location: weavon_data::concat3(&loc, ":", &(elem.name.local)),
                                    category: "DOCX_METADATA".to_owned(),
                                    detail: format!(
                                        "Non-empty <{}> survived in docProps/app.xml.",
                                        elem.name.local
                                    ),
                                });
                            }
                        });
                    }
                    let plain = collect_xml_dom_text_and_attrs(&doc.root);
                    scan_surface(verifier, &loc, &plain, leaks);
                }
                Err(err) => {
                    leaks.push(RedactionLeak {
                        location: loc.clone(),
                        category: "AUDIT_INCOMPLETE".to_owned(),
                        detail: format!("XML part failed bounded parse during verification: {err}"),
                    });
                    let fallback = extract_markup_text_and_attrs(&text);
                    scan_surface(verifier, &loc, &fallback, leaks);
                }
            }
        } else if lower.ends_with(".html") || lower.ends_with(".htm") {
            let plain = extract_markup_text_and_attrs(&text);
            scan_surface(verifier, &loc, &plain, leaks);
        } else {
            scan_surface(verifier, &loc, &text, leaks);
            let decoded = decode_html_and_xml_entities(&unwrap_cdata_markers(&text));
            if decoded != text {
                scan_surface(verifier, &loc, &decoded, leaks);
            }
        }
    }
    Ok(())
}

fn verify_text_output(
    bytes: &[u8],
    format: &str,
    verifier: &mut RedactionVerifier,
    checks: &mut Vec<String>,
    leaks: &mut Vec<RedactionLeak>,
) {
    checks.push(weavon_data::concat2(format, ".text_scan"));
    let text =
        decode_xml_bytes(bytes).unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned());
    let loc = weavon_data::concat2(format, ":output");
    verifier.scan_text(&loc, &text, leaks);

    let decoded = decode_html_and_xml_entities(&unwrap_cdata_markers(&text));
    if decoded != text {
        verifier.scan_text(&weavon_data::concat2(&loc, ":decoded"), &decoded, leaks);
    }

    let is_markup = matches!(
        format,
        "html"
            | "html4"
            | "html5"
            | "xhtml"
            | "xml"
            | "docbook"
            | "docbook4"
            | "docbook5"
            | "jats"
            | "tei"
            | "icml"
            | "opendocument"
            | "fb2"
    );
    if is_markup {
        let markup_plain = extract_markup_text_and_attrs(&text);
        verifier.scan_text(&weavon_data::concat2(&loc, ":markup"), &markup_plain, leaks);
        for comment in extract_xml_comments(&text) {
            let decoded_comment = decode_html_and_xml_entities(&comment);
            verifier.scan_text(
                &weavon_data::concat2(&loc, ":comment"),
                &decoded_comment,
                leaks,
            );
        }
    } else if matches!(
        format,
        "markdown" | "commonmark" | "commonmark_x" | "gfm" | "llm-markdown"
    ) {
        let unescaped = unescape_markdown_punctuation(&text);
        if unescaped != text {
            verifier.scan_text(&weavon_data::concat2(&loc, ":unescaped"), &unescaped, leaks);
        }
    }

    checks.push(weavon_data::concat2(format, ".embedded_data_uris"));
    let mut cursor = 0usize;
    let mut uri_idx = 0usize;
    while let Some(rel) = text[cursor..].find("data:image/") {
        let start = cursor + rel;
        let tail = &text[start..];
        let end_rel = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ')' | '>' | '<'))
            .unwrap_or(tail.len());
        let uri = &tail[..end_rel];
        uri_idx += 1;
        if let Some((_, img_bytes)) = decode_data_uri(uri, 32 << 20) {
            for finding in image_metadata_leaks(&img_bytes) {
                leaks.push(RedactionLeak {
                    location: format!("{format}:data-uri-{uri_idx}"),
                    category: "IMAGE_METADATA".to_owned(),
                    detail: finding,
                });
            }
        }
        cursor = start + end_rel.max(1);
    }
}

/// Visits every element in an [`XmlElement`] tree iteratively without recursion.
#[inline(never)]
fn walk_xml_elements_dyn(root: &XmlElement, visit: &mut dyn FnMut(&XmlElement)) {
    let mut stack = vec![root];
    while let Some(elem) = stack.pop() {
        visit(elem);
        for child in elem.children.iter().rev() {
            if let XmlNode::Element(el) = child {
                stack.push(el);
            }
        }
    }
}

fn walk_xml_elements(root: &XmlElement, mut visit: impl FnMut(&XmlElement)) {
    walk_xml_elements_dyn(root, &mut visit);
}

/// Extracts all text nodes (including CDATA decoded by the XML parser) and
/// attribute values from a parsed XML DOM, inserting newlines at block boundaries
/// while joining inline text runs seamlessly.
fn collect_xml_dom_text_and_attrs(root: &XmlElement) -> String {
    enum Step<'a> {
        Enter(&'a XmlElement),
        Text(&'a str),
        Break,
    }
    let is_block = |local: &str| {
        matches!(
            local,
            "p" | "tr"
                | "tc"
                | "br"
                | "cr"
                | "div"
                | "li"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
        )
    };
    let mut out = String::new();
    let mut attrs_out = String::new();
    let mut stack = vec![Step::Enter(root)];
    while let Some(step) = stack.pop() {
        match step {
            Step::Text(t) => out.push_str(t),
            Step::Break => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            Step::Enter(elem) => {
                for (_, val) in &elem.attrs {
                    if !val.is_empty() {
                        attrs_out.push('\n');
                        attrs_out.push_str(val);
                    }
                }
                if is_block(elem.name.local.as_str()) {
                    stack.push(Step::Break);
                }
                for child in elem.children.iter().rev() {
                    match child {
                        XmlNode::Element(el) => stack.push(Step::Enter(el)),
                        XmlNode::Text(t) => stack.push(Step::Text(t.as_str())),
                    }
                }
            }
        }
    }
    out.push_str(&attrs_out);
    out
}

/// Extracts raw bodies of all `<!-- ... -->` XML/HTML comments in `text`.
fn extract_xml_comments(text: &str) -> Vec<String> {
    let mut comments = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<!--") {
        let after = &rest[start + 4..];
        if let Some(end) = after.find("-->") {
            let body = after[..end].trim();
            if !body.is_empty() {
                comments.push(body.to_owned());
            }
            rest = &after[end + 3..];
        } else {
            let body = after.trim();
            if !body.is_empty() {
                comments.push(body.to_owned());
            }
            break;
        }
    }
    comments
}

/// Strips `<![CDATA[` and `]]>` delimiters while keeping all CDATA payload text.
fn unwrap_cdata_markers(text: &str) -> String {
    if !text.contains("<![CDATA[") {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<![CDATA[") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 9..];
        if let Some(end) = after.find("]]>") {
            out.push_str(&after[..end]);
            rest = &after[end + 3..];
        } else {
            out.push_str(after);
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// Quote-aware, CDATA-aware HTML/XML text + attribute extractor with full
/// XML & HTML5 character entity decoding.
fn extract_markup_text_and_attrs(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut text_out = String::with_capacity(src.len());
    let mut attrs_out = String::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        if src[pos..].starts_with("<![CDATA[") {
            let start = pos + 9;
            if let Some(end_rel) = src[start..].find("]]>") {
                text_out.push_str(&src[start..start + end_rel]);
                pos = start + end_rel + 3;
            } else {
                text_out.push_str(&src[start..]);
                break;
            }
            continue;
        }
        if src[pos..].starts_with("<!--") {
            let start = pos + 4;
            if let Some(end_rel) = src[start..].find("-->") {
                pos = start + end_rel + 3;
            } else {
                break;
            }
            continue;
        }
        if bytes[pos] == b'<' {
            // The redactor reads the text on each side of an image, a code
            // span or a line break as different runs, so the text here gets
            // a line break too. Thus `secret: <img src="u">.` does not give
            // the assignment `secret: .`.
            let name: String = src[pos + 1..]
                .trim_start_matches('/')
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .map(|ch| ch.to_ascii_lowercase())
                .collect();
            if matches!(
                name.as_str(),
                "img" | "br" | "hr" | "input" | "code" | "math" | "svg" | "video" | "audio"
            ) {
                text_out.push('\n');
            }
            pos += 1;
            let mut quote: Option<u8> = None;
            let mut attr_start = 0usize;
            while pos < bytes.len() {
                let b = bytes[pos];
                match quote {
                    Some(q) if b == q => {
                        let raw_attr = &src[attr_start..pos];
                        if !raw_attr.is_empty() {
                            attrs_out.push('\n');
                            attrs_out.push_str(&decode_html_and_xml_entities(raw_attr));
                        }
                        quote = None;
                        pos += 1;
                    }
                    Some(_) => pos += 1,
                    None if b == b'"' || b == b'\'' => {
                        quote = Some(b);
                        pos += 1;
                        attr_start = pos;
                    }
                    None if b == b'>' => {
                        pos += 1;
                        break;
                    }
                    None => pos += 1,
                }
            }
            continue;
        }
        let next_lt = src[pos..].find('<').map_or(bytes.len(), |r| pos + r);
        text_out.push_str(&decode_html_and_xml_entities(&src[pos..next_lt]));
        pos = next_lt;
    }
    text_out.push_str(&attrs_out);
    text_out
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// Decodes XML predefined entities, decimal/hex numeric character references
/// (`&#...;`, `&#x...;`), and HTML5 named character references (`&commat;`, etc.).
fn decode_html_and_xml_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after_amp = &rest[amp + 1..];
        let search_end = floor_char_boundary(after_amp, 36);
        let semi = after_amp[..search_end].find(';');
        let Some(semi) = semi else {
            out.push('&');
            rest = after_amp;
            continue;
        };
        let entity = &after_amp[..semi];
        let decoded: Option<std::borrow::Cow<'static, str>> = match entity {
            "amp" => Some(std::borrow::Cow::Borrowed("&")),
            "lt" => Some(std::borrow::Cow::Borrowed("<")),
            "gt" => Some(std::borrow::Cow::Borrowed(">")),
            "quot" => Some(std::borrow::Cow::Borrowed("\"")),
            "apos" => Some(std::borrow::Cow::Borrowed("'")),
            _ if entity.starts_with('#') => {
                let body = &entity[1..];
                let (digits, is_hex) = match body.strip_prefix(['x', 'X']) {
                    Some(hex) => (hex, true),
                    None => (body, false),
                };
                weavon::shared::numeric_entity(digits, is_hex)
                    .map(|ch| std::borrow::Cow::Owned(ch.to_string()))
            }
            _ if !entity.is_empty() && entity.bytes().all(|b| b.is_ascii_alphanumeric()) => {
                weavon::shared::named_entity(&weavon_data::concat2(entity, ";"))
                    .map(std::borrow::Cow::Borrowed)
            }
            _ => None,
        };
        if let Some(val) = decoded {
            out.push_str(&val);
            rest = &after_amp[semi + 1..];
        } else {
            out.push('&');
            rest = after_amp;
        }
    }
    out.push_str(rest);
    out
}

fn unescape_markdown_punctuation(text: &str) -> String {
    if !text.contains('\\') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some(&next) = chars.peek()
            && next.is_ascii_punctuation()
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(ch);
    }
    out
}
