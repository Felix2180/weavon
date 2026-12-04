//! Redacts a document and writes a report with counts.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

use weavon::ast::json::JsonWriter;
use weavon::ast::{Block, Inline, MetaValue, Pandoc, walk};
use weavon::redact::{RedactOptions, RedactProfile, RedactReport, redact_document};
use weavon::{
    CompatMode, ConfiguredNativeHost, Context, Error, Extension, FormatSpec, MediaItem,
    NetworkPolicy, Result, Writer, WriterOptions, formats,
};
use weavon_archive::media::{
    base64_encode, decode_data_uri, decode_percent_bytes, mime_from_extension,
};

use super::args::{Arg, Args};
use super::document::{LoadOptions, load, note, read_bytes, write_output};

pub(super) const USAGE: &str = "\
Usage: weavon redact INPUT [OPTIONS]

  -f, --from FORMAT       Set the input format.
  -t, --to FORMAT         Set the output format.
  -o, --output PATH       Write the redacted document to PATH.
      --profile PROFILE   Use pii, secrets, metadata or all. The default is all.
      --scrub-metadata     Remove document metadata with any profile.
      --term WORD         Replace a literal term. Repeat for more terms.
      --terms-file PATH   Read one literal term per line.
      --ignore-case       Match literal terms without case differences.
      --pattern PAT       Match a glob. Use *, ?, \\d, \\w, or a range such as [a-z].
      --replacement TEXT  Use TEXT in place of each match.
      --typed-placeholders  Include the category in each default placeholder.
      --report FORMAT     Write the audit report as text or json.
      --dry-run           Write only the audit report to standard output.
";

const OPTIONS: &[&str] = &[
    "from",
    "to",
    "output",
    "profile",
    "scrub-metadata",
    "term",
    "terms-file",
    "ignore-case",
    "case-insensitive",
    "pattern",
    "replacement",
    "typed-placeholders",
    "report",
    "dry-run",
];

pub(super) fn run(arguments: &[String]) -> Result<i32> {
    let mut args = Args::new("redact", OPTIONS, arguments);
    let mut rule = RedactOptions::default();
    let mut read = LoadOptions::default();
    let (mut input, mut output, mut to) = (None, None, None);
    let mut report_format = None;
    let mut dry_run = false;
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
                            return Err(Error::Option(
                                "Use pii, secrets, metadata or all with --profile.".into(),
                            ));
                        }
                    };
                }
                "--term" => rule.terms.push(args.value(&name, value)?),
                "--terms-file" => {
                    let path = args.value(&name, value)?;
                    if path == "-" {
                        return Err(Error::Option(
                            "Specify a file path for --terms-file.".into(),
                        ));
                    }
                    let bytes = read_bytes(Some(&path), &mut context)?;
                    let terms = std::str::from_utf8(&bytes)
                        .map_err(|_| Error::Option("The terms file must use UTF-8.".into()))?;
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
                        _ => return Err(Error::Option("Use text or json with --report.".into())),
                    });
                }
                "--ignore-case"
                | "--case-insensitive"
                | "--typed-placeholders"
                | "--dry-run"
                | "--scrub-metadata" => {
                    args.flag(&name, value)?;
                    match name.as_str() {
                        "--ignore-case" | "--case-insensitive" => rule.case_insensitive = true,
                        "--typed-placeholders" => rule.typed_placeholders = true,
                        "--scrub-metadata" => rule.scrub_metadata = true,
                        _ => dry_run = true,
                    }
                }
                _ => return Err(args.unknown(&name)),
            },
        }
    }
    let input = input.ok_or_else(|| Error::Option("Specify an input for redact.".into()))?;
    let mut doc = load(Some(&input), &read, &mut context)?.doc;
    load_images(&mut doc, &input, &mut context);
    let report = redact_document(&mut doc, &mut context.media, &rule)?;
    if report.skipped_images != 0 && report_format != Some(true) {
        note(&format!(
            "Warning: Omitted {} malformed images during redaction.",
            report.skipped_images
        ));
    }
    if dry_run {
        write_output(
            None,
            report_text(&report, report_format.unwrap_or(false)).as_bytes(),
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
    let bytes = if spec.name == "pdf" {
        weavon_pdf::write_embedded_pdf(
            &doc,
            &weavon_pdf::EmbeddedPdfOptions::default(),
            &mut context,
        )?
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
        let body = writer.write(&doc, &options, &mut context)?.into_bytes();
        if matches!(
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
            let mut front_matter = format!("---\n{}\n---\n\n", fields.as_str()).into_bytes();
            front_matter.extend(body);
            front_matter
        } else {
            body
        }
    };
    write_output(output.as_deref(), &bytes)?;
    if let Some(json) = report_format {
        let text = report_text(&report, json);
        if output.as_deref().is_some_and(|path| path != "-") {
            write_output(None, text.as_bytes())?;
        } else {
            std::io::stderr()
                .write_all(text.as_bytes())
                .map_err(|e| weavon::error::io_error("<stderr>", "hPutStr", &e))?;
        }
    }
    Ok(0)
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
        .map_err(|_| Error::App("The Markdown writer returned invalid UTF-8.".into()))?;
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
    let mut names = BTreeMap::new();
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

fn report_text(report: &RedactReport, json: bool) -> String {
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
        text
    };
    text.push('\n');
    text
}
