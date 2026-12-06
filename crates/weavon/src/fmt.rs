//! The Markdown formatter (`weavon fmt`, ADR 34 item 9).
//!
//! The formatter reads Pandoc Markdown and writes it again in one canonical
//! form: ATX headings, `-` bullets, fenced code blocks with attributes, pipe
//! tables, and notes at the end.
//! Each YAML metadata block stays byte for byte in its place, and a `%`
//! title block stays at the start. Windows line ends become `\n`.
//!
//! Before it gives output, the formatter reads its own output again and
//! compares the document tree with the tree of the input. When the trees
//! are not equivalent, it gives an error and no output.

use weavon_ast::walk::{walk_blocks_mut, walk_inlines_mut};
use weavon_ast::{Block, Format, Inline, Meta, Pandoc};
use weavon_core::{
    Context, Diagnostic, Error, Extension, ReaderOptions, Result, WrapOption, WriterOptions,
    default_extensions,
};

/// The settings of [`format_markdown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FmtOptions {
    /// The line width for [`WrapOption::WrapAuto`]. The default is 80.
    pub columns: usize,
    /// The line wrapping. The default, [`WrapOption::WrapPreserve`], keeps
    /// the line breaks of the source.
    pub wrap: WrapOption,
    /// Compares the trees of the input and the output, and refuses output
    /// that changes the document. The default is `true`.
    pub verify_ast: bool,
}

impl Default for FmtOptions {
    fn default() -> Self {
        FmtOptions {
            columns: 80,
            wrap: WrapOption::WrapPreserve,
            verify_ast: true,
        }
    }
}

/// The result of [`format_markdown`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FmtResult {
    /// The formatted text.
    pub formatted: String,
    /// `true` when the formatted text differs from the source.
    pub changed: bool,
}

/// Formats Pandoc Markdown.
///
/// The reader uses the `markdown` defaults (YAML metadata, pipe tables,
/// footnotes, fenced code, math, task lists and strikeout). When the source
/// has a callout or alert line (`> [!`), the reader also uses `x_callouts`
/// and `x_alerts`.
///
/// # Errors
///
/// A read or write error stops the function. With `verify_ast`, a
/// formatted text with another document tree gives the error diagnostic
/// `E_FMT_AST_MISMATCH` and an error.
pub fn format_markdown(
    source: &str,
    options: &FmtOptions,
    context: &mut Context,
) -> Result<FmtResult> {
    // Windows line ends become `\n`, so the output never mixes the two.
    let text = source.replace("\r\n", "\n");
    let reader_options = reader_options(&text);
    let doc = weavon_markdown::read_markdown(&text, "", &reader_options, context)?;
    context.check_deadline()?;
    let parts = MetadataParts::split(&text);
    let body = weavon_markdown::read_markdown(&parts.body, "", &reader_options, context)?;
    context.check_deadline()?;
    let mut writer_options = WriterOptions::default();
    writer_options.extensions = default_extensions("markdown");
    // A table that a pipe table can show is a pipe table. Other tables
    // keep the grid form.
    writer_options.extensions.disable(Extension::SimpleTables);
    writer_options
        .extensions
        .disable(Extension::MultilineTables);
    writer_options.wrap_text = options.wrap;
    writer_options.columns = i64::try_from(options.columns).unwrap_or(i64::MAX);
    let mut body = Pandoc {
        meta: Meta::default(),
        blocks: body.blocks,
    };
    fence_raw_blocks(&mut body, &writer_options, &reader_options, context)?;
    let written =
        weavon_markdown_writer::write_round_trip_markdown(&body, &writer_options, context)?;
    let written = parts.restore(written.trim_matches('\n'));
    let mut formatted = parts.title_block.clone();
    if !written.is_empty() {
        if !formatted.is_empty() {
            formatted.push('\n');
        }
        formatted.push_str(&written);
        formatted.push('\n');
    }
    if options.verify_ast {
        context.check_deadline()?;
        let again = weavon_markdown::read_markdown(&formatted, "", &reader_options, context)?;
        let normalize_breaks = options.wrap != WrapOption::WrapPreserve;
        if normalized(doc, normalize_breaks) != normalized(again, normalize_breaks) {
            let message = "the formatted Markdown has another document tree than the source, so weavon fmt refuses to write it";
            context.emit_diagnostic(
                Diagnostic::error("E_FMT_AST_MISMATCH", message).with_help(
                    "report the input; use `--wrap=preserve` or leave the file as it is",
                ),
            );
            return Err(Error::App(weavon_core::shared::text_from(message)));
        }
    }
    Ok(FmtResult {
        changed: formatted != source,
        formatted,
    })
}

/// Puts each raw block that the writer cannot write in a form that the
/// reader reads back into a fenced raw block (```` ```{=html} ````). The
/// writer writes the raw HTML `<b>x</b>` as it is, for example, and the
/// reader then reads a paragraph with raw inline HTML.
///
/// The fenced block is a raw Markdown block, which the writer copies to the
/// output. Each raw block gets a trial write and read in a separate context,
/// so the trial gives no messages.
fn fence_raw_blocks(
    doc: &mut Pandoc,
    writer_options: &WriterOptions,
    reader_options: &ReaderOptions,
    context: &Context,
) -> Result<()> {
    let mut failure = None;
    #[inline(never)]
    fn visit(
        block: &mut Block,
        reader_options: &ReaderOptions,
        writer_options: &WriterOptions,
        context: &Context,
        failure: &mut Option<weavon_core::Error>,
    ) {
        let Block::RawBlock(raw) = &*block else {
            return;
        };
        let (format, text) = (raw.0.as_str().to_owned(), raw.1.clone());
        if failure.is_some() || format == "markdown" {
            return;
        }
        let mut trial = Context::pure();
        trial.limits = context.limits;
        let alone = Pandoc {
            meta: Meta::default(),
            blocks: vec![block.clone()],
        };
        let same =
            weavon_markdown_writer::write_round_trip_markdown(&alone, writer_options, &mut trial)
                .and_then(|written| {
                    weavon_markdown::read_markdown(&written, "", reader_options, &mut trial)
                })
                .map(|again| again.blocks == alone.blocks);
        match same {
            Ok(true) => {}
            Ok(false) => {
                let mut ticks = 3;
                let mut run = 0;
                for ch in text.chars() {
                    run = if ch == '`' { run + 1 } else { 0 };
                    ticks = ticks.max(run + 1);
                }
                let fence = "`".repeat(ticks);
                let fenced = format!("{fence}{{={format}}}\n{text}\n{fence}");
                *block = Block::raw_block(Format::new("markdown"), fenced.into());
            }
            Err(error) => *failure = Some(error),
        }
    }
    walk_blocks_mut(doc, |block| {
        visit(block, reader_options, writer_options, context, &mut failure);
    });
    failure.map_or(Ok(()), Err)
}

/// Returns the reader settings for a source.
fn reader_options(source: &str) -> ReaderOptions {
    let mut options = ReaderOptions::default();
    options.extensions = default_extensions("markdown");
    if source.contains("[!") {
        options.extensions.enable(Extension::XCallouts);
        options.extensions.enable(Extension::XAlerts);
    }
    options
}

/// The metadata blocks of a source, which the writer does not write.
///
/// A `%` title block at the start stays at the start. Each YAML metadata
/// block becomes a marker paragraph in `body`, and [`Self::restore`] puts
/// the block back in place of its marker, byte for byte.
#[derive(Debug, Default, PartialEq, Eq)]
struct MetadataParts {
    /// The lines of the `%` title block, each with its line end.
    title_block: String,
    /// The source without the title block, with a marker for each YAML
    /// block.
    body: String,
    /// The marker and the text of each YAML block, without the last line
    /// end.
    blocks: Vec<(String, String)>,
}

impl MetadataParts {
    fn split(source: &str) -> MetadataParts {
        let mut parts = MetadataParts::default();
        let mut rest = source;
        if rest.starts_with('%') {
            let mut end = 0;
            for line in rest.split_inclusive('\n') {
                let continues = line.starts_with('%')
                    || (end > 0 && line.starts_with([' ', '\t']) && !line.trim().is_empty());
                if !continues {
                    break;
                }
                end += line.len();
            }
            parts.title_block = rest.get(..end).unwrap_or("").to_owned();
            if !parts.title_block.ends_with('\n') {
                parts.title_block.push('\n');
            }
            rest = rest.get(end..).unwrap_or("");
        }
        let mut stem = String::from("weavonfmtmeta");
        while source.contains(&stem) {
            stem.push('q');
        }
        let mut position = 0;
        for (start, end) in yaml_blocks(rest) {
            parts.body.push_str(rest.get(position..start).unwrap_or(""));
            let marker = format!("{stem}{}", parts.blocks.len());
            parts.body.push_str(&marker);
            parts.body.push_str("\n\n");
            let block = rest
                .get(start..end)
                .unwrap_or("")
                .trim_end_matches('\n')
                .to_owned();
            parts.blocks.push((marker, block));
            position = end;
        }
        parts.body.push_str(rest.get(position..).unwrap_or(""));
        parts
    }

    /// Puts each YAML block back in place of the paragraph of its marker.
    fn restore(&self, written: &str) -> String {
        if self.blocks.is_empty() {
            return written.to_owned();
        }
        let mut out = String::with_capacity(written.len());
        for (index, line) in written.split('\n').enumerate() {
            if index > 0 {
                out.push('\n');
            }
            match self.blocks.iter().find(|(marker, _)| marker == line) {
                Some((_, block)) => out.push_str(block),
                None => out.push_str(line),
            }
        }
        out
    }
}

/// Returns the byte ranges of the YAML metadata blocks of a source. A block
/// starts with a `---` line at the start or after a blank line, and the
/// next line is not blank. It ends with a `---` or `...` line, and its
/// text must be a YAML mapping. Fenced code is skipped.
fn yaml_blocks(source: &str) -> Vec<(usize, usize)> {
    let lines: Vec<(usize, &str)> = source
        .split_inclusive('\n')
        .scan(0, |offset, line| {
            let start = *offset;
            *offset += line.len();
            Some((start, line))
        })
        .collect();
    let mut blocks = Vec::new();
    let mut fence: Option<&str> = None;
    let mut index = 0;
    while let Some(&(start, line)) = lines.get(index) {
        let text = line.trim_end();
        let trimmed = text.trim_start();
        if let Some(open) = fence {
            if trimmed.starts_with(open) {
                fence = None;
            }
            index += 1;
            continue;
        }
        if trimmed.starts_with("```") {
            fence = Some("```");
        } else if trimmed.starts_with("~~~") {
            fence = Some("~~~");
        }
        let after_blank = index
            .checked_sub(1)
            .and_then(|i| lines.get(i))
            .is_none_or(|(_, prev)| prev.trim().is_empty());
        let next_has_text = lines
            .get(index + 1)
            .is_some_and(|(_, next)| !next.trim().is_empty());
        if fence.is_none() && text == "---" && after_blank && next_has_text {
            let close = lines
                .get(index + 1..)
                .unwrap_or_default()
                .iter()
                .position(|(_, line)| matches!(line.trim_end(), "---" | "..."))
                .map(|offset| index + 1 + offset);
            if let Some(close) = close
                && let Some(&(close_start, close_line)) = lines.get(close)
                && let Some(&(next_start, _)) = lines.get(index + 1)
            {
                let inner = source.get(next_start..close_start).unwrap_or("");
                let is_mapping = weavon_yaml::parse_single(inner, weavon_yaml::Limits::default())
                    .is_ok_and(|node| matches!(node.kind, weavon_yaml::Kind::Mapping(_)));
                if is_mapping {
                    blocks.push((start, close_start + close_line.len()));
                    index = close + 1;
                    continue;
                }
            }
        }
        index += 1;
    }
    blocks
}

/// Returns the document with a space in place of each soft break when
/// `breaks` is set.
fn normalized(mut doc: Pandoc, breaks: bool) -> Pandoc {
    if breaks {
        walk_inlines_mut(&mut doc, |inline| {
            if *inline == Inline::SoftBreak {
                *inline = Inline::Space;
            }
        });
    }
    doc
}

#[cfg(test)]
mod tests;
