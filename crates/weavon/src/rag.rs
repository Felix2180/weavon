//! Document preparation for language models and retrieval (ADR 34 item 6).
//!
//! - [`clean_ast_for_llm`] removes the markup that a language model does not
//!   need: raw HTML, wrapper divs and spans, and attributes.
//! - [`chunk_document`] splits a document into chunks for retrieval. Each
//!   chunk has its heading breadcrumbs and a token estimate.
//! - [`chunks_to_jsonl`] writes the chunks as JSON Lines.
//! - [`render_llms_txt`] writes `llms.txt` and `llms-full.txt` for a site.

use std::collections::BTreeMap;

use weavon_ast::callout::Callout;
use weavon_ast::{Attr, Block, Inline, Meta, Pandoc, Table, Target};
use weavon_core::{
    CompatMode, Context, Error, ProgressEvent, Result, Stage, Writer, WriterOptions,
};

use crate::formats;
use crate::util::{child_block_lists_mut, has_scheme, meta_text, normalize_path, stringify};

/// The span classes of tracked changes, which the cleaner keeps.
const TRACKED_CHANGE_CLASSES: &[&str] = &[
    "insertion",
    "deletion",
    "paragraph-insertion",
    "paragraph-deletion",
    "comment-start",
    "comment-end",
];

/// Removes markup that a language model does not need.
///
/// The function removes raw blocks and raw inlines, unwraps each div that is
/// not a canonical callout and each span that is not a tracked change,
/// clears the attributes of headings, code, links, images, figures and
/// tables (a code block keeps its language class), replaces a link around an
/// image to the same URL with the image, and resolves relative link and
/// image targets against `base_url`.
pub fn clean_ast_for_llm(doc: &mut Pandoc, base_url: Option<&str>) {
    let mut blocks = std::mem::take(&mut doc.blocks);
    clean_blocks(&mut blocks, base_url);
    doc.blocks = blocks;
}

/// Resolves the relative link and image targets of a document against
/// `base_url`, and changes nothing else.
pub fn resolve_relative_urls(doc: &mut Pandoc, base_url: &str) {
    weavon_ast::walk::walk_inlines_mut(doc, |inline| {
        if let Inline::Link(b) | Inline::Image(b) = inline {
            b.2.url = resolve_url(base_url, &b.2.url).into();
        }
    });
}

fn clean_blocks(blocks: &mut Vec<Block>, base_url: Option<&str>) {
    let mut out = Vec::with_capacity(blocks.len());
    for mut block in std::mem::take(blocks) {
        for list in child_block_lists_mut(&mut block) {
            clean_blocks(list, base_url);
        }
        match block {
            Block::RawBlock(_) => {}
            Block::Div(b) => {
                let (attr, children) = *b;
                match Callout::try_from_block(Block::div(attr, children)) {
                    Ok(mut callout) => {
                        callout.id.clear();
                        callout.extra_classes.clear();
                        callout.extra_attrs.clear();
                        out.push(callout.into_block());
                    }
                    Err(Block::Div(b)) => {
                        let (_, children) = *b;
                        out.extend(children);
                    }
                    Err(other) => out.push(other),
                }
            }
            mut other => {
                clean_block(&mut other, base_url);
                dedup_figure_caption(&mut other);
                if !is_empty_block(&other) {
                    out.push(other);
                }
            }
        }
    }
    *blocks = out;
}

fn is_empty_block(block: &Block) -> bool {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) => inlines
            .iter()
            .all(|inline| matches!(inline, Inline::Space | Inline::SoftBreak)),
        _ => false,
    }
}

fn is_plain_caption_blocks(blocks: &[Block]) -> bool {
    blocks.iter().all(|block| match block {
        Block::Plain(inlines) | Block::Para(inlines) => inlines.iter().all(|inline| {
            matches!(
                inline,
                Inline::Str(_) | Inline::Space | Inline::SoftBreak | Inline::LineBreak
            )
        }),
        _ => false,
    })
}

/// Unwraps a single-image `Figure` whose caption is plain text (no links or
/// rich inline markup) and either empty or duplicates the image's alt text so
/// `llm-markdown` does not emit the alt text twice.
fn dedup_figure_caption(block: &mut Block) {
    let Block::Figure(fig) = block else {
        return;
    };
    let single_image = match fig.2.as_slice() {
        [Block::Plain(inlines) | Block::Para(inlines)] => match inlines.as_slice() {
            [Inline::Image(img)] => Some(img),
            _ => None,
        },
        _ => None,
    };
    let Some(img) = single_image else {
        return;
    };
    if !is_plain_caption_blocks(&fig.1.long) {
        return;
    }
    let alt_text = one_line(&stringify(&img.1));
    let caption_text = one_line(&weavon_core::shared::stringify_blocks(&fig.1.long));
    if caption_text.is_empty() || caption_text == alt_text {
        let image = Inline::Image(img.clone());
        *block = Block::Para(vec![image]);
    }
}

fn clean_block(block: &mut Block, base_url: Option<&str>) {
    match block {
        Block::Plain(inlines) | Block::Para(inlines) => clean_inlines(inlines, base_url),
        Block::Header(b) => {
            let (_, attr, inlines) = &mut **b;
            *attr = Attr::default();
            clean_inlines(inlines, base_url);
        }
        Block::LineBlock(lines) => {
            for line in lines {
                clean_inlines(line, base_url);
            }
        }
        Block::CodeBlock(b) => {
            let (attr, _) = &mut **b;
            let language = attr
                .classes
                .iter()
                .find(|class| class.as_str() != "sourceCode" && !class.is_empty())
                .cloned();
            *attr = Attr::new("", language.into_iter().collect(), vec![]);
        }
        Block::DefinitionList(items) => {
            for (term, _) in items {
                clean_inlines(term, base_url);
            }
        }
        Block::Figure(b) => {
            let (attr, caption, _) = &mut **b;
            *attr = Attr::default();
            if let Some(short) = &mut caption.short {
                clean_inlines(short, base_url);
            }
        }
        Block::Table(table) => clean_table(table, base_url),
        Block::BlockQuote(_)
        | Block::OrderedList(_)
        | Block::BulletList(_)
        | Block::RawBlock(_)
        | Block::HorizontalRule
        | Block::Div(_) => {}
    }
}

fn clean_table(table: &mut Table, base_url: Option<&str>) {
    table.attr = Attr::default();
    table.head.attr = Attr::default();
    table.foot.attr = Attr::default();
    if let Some(short) = &mut table.caption.short {
        clean_inlines(short, base_url);
    }
    let rows = table
        .head
        .rows
        .iter_mut()
        .chain(table.bodies.iter_mut().flat_map(|body| {
            body.attr = Attr::default();
            body.head.iter_mut().chain(body.body.iter_mut())
        }))
        .chain(table.foot.rows.iter_mut());
    for row in rows {
        row.attr = Attr::default();
        for cell in &mut row.cells {
            cell.attr = Attr::default();
        }
    }
}

fn clean_inlines(inlines: &mut Vec<Inline>, base_url: Option<&str>) {
    let mut out = Vec::with_capacity(inlines.len());
    for mut inline in std::mem::take(inlines) {
        match &mut inline {
            Inline::Emph(children)
            | Inline::Underline(children)
            | Inline::Strong(children)
            | Inline::Strikeout(children)
            | Inline::Superscript(children)
            | Inline::Subscript(children)
            | Inline::SmallCaps(children)
            | Inline::Quoted(_, children) => clean_inlines(children, base_url),
            Inline::Cite(b) => {
                let (_, children) = &mut **b;
                clean_inlines(children, base_url)
            }
            Inline::Span(b) => {
                let (_, children) = &mut **b;
                clean_inlines(children, base_url);
            }
            Inline::Link(b) | Inline::Image(b) => {
                let (_, children, _) = &mut **b;
                clean_inlines(children, base_url);
            }
            Inline::Note(blocks) => clean_blocks(blocks, base_url),
            _ => {}
        }
        match inline {
            Inline::RawInline(_) => {}
            Inline::Span(b) => {
                let (attr, children) = *b;
                if attr
                    .classes
                    .iter()
                    .any(|class| TRACKED_CHANGE_CLASSES.contains(&class.as_str()))
                {
                    out.push(Inline::span(attr, children));
                } else {
                    out.extend(children);
                }
            }
            Inline::Code(b) => {
                let (_, text) = *b;
                out.push(Inline::code(Attr::default(), text));
            }
            Inline::Image(b) => {
                let (_, alt, target) = *b;
                out.push(Inline::image(
                    Attr::default(),
                    alt,
                    resolve_target(target, base_url),
                ));
            }
            Inline::Link(b) => {
                let (_, children, target) = *b;
                let target = resolve_target(target, base_url);
                match children.as_slice() {
                    [Inline::Image(img)] if img.2.url == target.url => {
                        out.extend(children);
                    }
                    _ => out.push(Inline::link(Attr::default(), children, target)),
                }
            }
            other => out.push(other),
        }
    }
    *inlines = out;
}

fn resolve_target(mut target: Target, base_url: Option<&str>) -> Target {
    if let Some(base) = base_url {
        target.url = resolve_url(base, &target.url).into();
    }
    target
}

/// Resolves a URL reference against a base URL.
///
/// An empty reference, a fragment (`#x`) and a reference with a scheme
/// (`https:`, `mailto:`, `data:`) stay unchanged. `//host/x` takes the
/// scheme of the base, `/x` takes its origin, and `x` or `../x` take its
/// folder.
pub fn resolve_url(base: &str, reference: &str) -> String {
    if reference.is_empty() || reference.starts_with('#') || has_scheme(reference) {
        return reference.to_owned();
    }
    let base = base.split(['#', '?']).next().unwrap_or(base);
    // A drive prefix is a path here, even though RFC 3986 accepts a one-letter scheme.
    let drive_path =
        matches!(reference.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
    if !drive_path
        && reference.trim() == reference
        && let Some(url) = weavon_core::resolve_redirect(base, reference)
    {
        return url;
    }
    let (scheme, rest) = match base.find("://") {
        Some(at) => base.split_at_checked(at + 3).unwrap_or(("", base)),
        None => ("", base),
    };
    let (authority, path) = if scheme.is_empty() {
        ("", rest)
    } else {
        match rest.find('/') {
            Some(at) => rest.split_at_checked(at).unwrap_or((rest, "")),
            None => (rest, ""),
        }
    };
    if let Some(net) = reference.strip_prefix("//") {
        let scheme_name = scheme.trim_end_matches("//");
        return format!("{scheme_name}//{net}");
    }
    let (ref_path, suffix) = match reference.find(['?', '#']) {
        Some(at) => reference.split_at_checked(at).unwrap_or((reference, "")),
        None => (reference, ""),
    };
    let joined = if ref_path.is_empty() {
        path.to_owned()
    } else if ref_path.starts_with('/') {
        ref_path.to_owned()
    } else {
        let dir = match path.rfind('/') {
            Some(at) => path.get(..=at).unwrap_or(""),
            None if scheme.is_empty() && !path.is_empty() => "",
            None => "/",
        };
        format!("{dir}{ref_path}")
    };
    let mut normalized = if joined.is_empty() {
        String::new()
    } else {
        let mut normalized = normalize_path(&joined);
        if (ref_path.ends_with('/') || ref_path.ends_with("/.") || ref_path.ends_with("/.."))
            && !normalized.ends_with('/')
        {
            normalized.push('/');
        }
        normalized
    };
    if !scheme.is_empty() && !normalized.starts_with('/') {
        normalized.insert(0, '/');
    }
    format!("{scheme}{authority}{normalized}{suffix}")
}

/// The settings of [`chunk_document`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkOptions {
    /// The largest token estimate of a chunk. The default is 512.
    pub max_tokens: usize,
    /// The tokens of text that a chunk repeats from the end of the previous
    /// chunk in the same section. The default is 64. Zero means no overlap.
    pub overlap_tokens: usize,
    /// Keeps each table in one chunk when it fits. The default is `true`.
    pub preserve_tables: bool,
    /// Keeps each code block in one chunk when it fits. The default is `true`.
    pub preserve_code_blocks: bool,
}

impl Default for ChunkOptions {
    fn default() -> Self {
        ChunkOptions {
            max_tokens: 512,
            overlap_tokens: 64,
            preserve_tables: true,
            preserve_code_blocks: true,
        }
    }
}

/// One chunk of a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocChunk {
    /// The position of the chunk, from 0.
    pub index: usize,
    /// The heading texts from the top level down to the section of the chunk.
    pub heading_path: Vec<String>,
    /// The text of the chunk as clean Markdown.
    pub markdown: String,
    /// The token estimate of `markdown` ([`estimate_tokens`]).
    pub token_estimate: usize,
    /// The number of characters of `markdown`.
    pub char_count: usize,
    /// The index of the first top-level block of the chunk.
    pub block_start: usize,
    /// The index after the last top-level block of the chunk.
    pub block_end: usize,
    /// The plain-text document metadata, for example `title` and `author`.
    pub metadata: BTreeMap<String, String>,
}

/// Returns a deterministic token estimate for a text.
///
/// The estimate is the mean of a count by characters (`(chars + 3) / 4`)
/// and a count by words (four tokens for each three words). An empty text
/// gives 0.
pub fn estimate_tokens(text: &str) -> usize {
    let chars = text.chars().count();
    if chars == 0 {
        return 0;
    }
    let words = text.split_whitespace().count();
    let by_chars = chars.div_ceil(4);
    let by_words = (words * 4).div_ceil(3);
    (by_chars + by_words).div_ceil(2).max(1)
}

/// One block for the chunker: its top-level index and its Markdown.
struct Piece {
    top: usize,
    markdown: String,
    tokens: usize,
    /// A paragraph-like block, which the overlap can cut.
    textual: bool,
}

/// Splits a document into chunks.
///
/// A heading starts a new chunk and sets the heading path. The chunker adds
/// blocks to a chunk up to `max_tokens`. It does not split a table or a
/// code block (with the `preserve_*` settings) unless the block alone is
/// larger than `max_tokens`. Then the table splits between rows and the code
/// block between lines. Other large blocks split between words. A non-callout
/// div is read as its content.
///
/// # Errors
///
/// The function fails when a writer fails, when the cancel token or the
/// deadline of `context` stops it, or when the chunks together pass
/// `context.limits.max_output_size` bytes. Each chunk holds a copy of the
/// metadata and the heading path, so the count includes them.
pub fn chunk_document(
    doc: &Pandoc,
    options: &ChunkOptions,
    context: &mut Context,
) -> Result<Vec<DocChunk>> {
    context.report_progress(&ProgressEvent::new(Stage::Chunk));
    let max_tokens = options.max_tokens.max(1);
    let metadata = plain_metadata(&doc.meta);
    let metadata_bytes = metadata
        .iter()
        .map(|(key, value)| key.len() + value.len())
        .sum();
    let mut flat = Vec::new();
    for (top, block) in doc.blocks.iter().enumerate() {
        flatten(top, block, &mut flat);
    }
    let mut builder = Builder {
        options: *options,
        max_tokens,
        metadata,
        chunks: Vec::new(),
        current: Vec::new(),
        current_tokens: 0,
        path: Vec::new(),
        chunk_path: Vec::new(),
        bytes: 0,
        limit: usize::try_from(context.limits.max_output_size).unwrap_or(usize::MAX),
        metadata_bytes,
    };
    for (top, block) in flat {
        context.check_deadline()?;
        if let Block::Header(b) = block {
            let (level, _, inlines) = &**b;
            builder.flush(false, context)?;
            let depth = usize::try_from((*level).clamp(1, 6)).unwrap_or(1);
            builder.path.truncate(depth - 1);
            builder.path.push(stringify(inlines).trim().to_owned());
        }
        for piece in pieces(top, block, options, max_tokens, context)? {
            builder.push(piece, context)?;
        }
    }
    builder.flush(false, context)?;
    Ok(builder.chunks)
}

/// Lists the blocks in reading order. A div that is not a callout gives its
/// content.
fn flatten<'a>(top: usize, block: &'a Block, out: &mut Vec<(usize, &'a Block)>) {
    match block {
        Block::Div(b) if Callout::from_block(block).is_none() => {
            let (_, children) = &**b;
            for child in children {
                flatten(top, child, out);
            }
        }
        _ => out.push((top, block)),
    }
}

/// Renders one block as clean Markdown.
fn render(mut blocks: Vec<Block>, context: &mut Context) -> Result<String> {
    for block in &mut blocks {
        dedup_figure_caption(block);
    }
    let doc = Pandoc {
        meta: Meta::default(),
        blocks,
    };
    let Some(Writer::Text(writer)) = formats::writer_with_mode("llm-markdown", CompatMode::Native)
    else {
        return Err(Error::UnknownWriter(weavon_core::shared::text_from(
            "llm-markdown",
        )));
    };
    let text = writer.write(&doc, &WriterOptions::default(), context)?;
    Ok(text.trim_end().to_owned())
}

/// Renders a block, and splits it when it is larger than `max_tokens`.
fn pieces(
    top: usize,
    block: &Block,
    options: &ChunkOptions,
    max_tokens: usize,
    context: &mut Context,
) -> Result<Vec<Piece>> {
    let markdown = render(vec![block.clone()], context)?;
    let tokens = estimate_tokens(&markdown);
    let textual = matches!(
        block,
        Block::Para(_) | Block::Plain(_) | Block::LineBlock(_) | Block::BlockQuote(_)
    );
    // A table or a code block that the settings do not keep whole splits
    // into small parts, which fill the room at the end of a chunk.
    let limit = match block {
        Block::Table(_) if !options.preserve_tables => (max_tokens / 4).max(1),
        Block::CodeBlock(_) if !options.preserve_code_blocks => (max_tokens / 4).max(1),
        _ => max_tokens,
    };
    if tokens <= limit {
        return Ok(vec![Piece {
            top,
            markdown,
            tokens,
            textual,
        }]);
    }
    let parts = match block {
        Block::CodeBlock(b) => {
            let (attr, code) = &**b;
            split_code(attr, code, limit, context)?
        }
        Block::Table(table) if !table.bodies.is_empty() => split_table(table, limit, context)?,
        // Each part leaves room for the overlap that the next chunk takes
        // from the part before it, so the overlap also works inside one
        // long paragraph, while still keeping atomic units (such as links)
        // whole whenever they fit the full chunk budget `limit`.
        _ if textual => split_words(&markdown, limit - overlap_limit(options, max_tokens), limit),
        _ => split_words(&markdown, limit, limit),
    };
    Ok(parts
        .into_iter()
        .map(|markdown| Piece {
            top,
            tokens: estimate_tokens(&markdown),
            markdown,
            textual,
        })
        .collect())
}

/// The smallest token estimate of a text that is not empty
/// (`estimate_tokens("a")`). A smaller limit cannot make smaller parts.
const MIN_TOKENS: usize = 2;

/// Returns the largest overlap of a chunk: at most half of `max_tokens`.
fn overlap_limit(options: &ChunkOptions, max_tokens: usize) -> usize {
    options.overlap_tokens.min(max_tokens / 2)
}

/// Splits `text` between characters into parts with at most `max_tokens`
/// each, for a word or a code line that is larger than `max_tokens`. Each
/// part has at least one character, so a limit below the estimate of one
/// character gives parts of one character.
fn split_chars(text: &str, max_tokens: usize) -> Vec<String> {
    let estimate =
        |chars: usize, words: usize| (chars.div_ceil(4) + (words * 4).div_ceil(3)).div_ceil(2);
    let mut parts = Vec::new();
    let mut current = String::new();
    let (mut chars, mut words) = (0, 0);
    let mut previous_space = true;
    for ch in text.chars() {
        let space = ch.is_whitespace();
        let new_word = !space && previous_space;
        let next_words = words + usize::from(new_word);
        if chars > 0 && estimate(chars + 1, next_words) > max_tokens {
            parts.push(std::mem::take(&mut current));
            chars = 0;
            words = usize::from(!space);
        } else {
            words = next_words;
        }
        current.push(ch);
        chars += 1;
        previous_space = space;
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

fn split_code_line(
    line: &str,
    max_tokens: usize,
    render_code: &impl Fn(&str, &mut Context) -> Result<String>,
    context: &mut Context,
) -> Result<Vec<String>> {
    let char_offsets: Vec<usize> = line.char_indices().map(|(i, _)| i).collect();
    if char_offsets.is_empty() {
        return Ok(vec![render_code("", context)?]);
    }
    let total_chars = char_offsets.len();
    let byte_end = |char_idx: usize| char_offsets.get(char_idx).copied().unwrap_or(line.len());
    let mut parts = Vec::new();
    let mut start_char = 0;
    // `estimate_tokens` is at least `chars / 8`, so capping the initial search
    // window keeps splitting `O(N log B)` instead of `O(N^2)` on long lines.
    let initial_cap = max_tokens.saturating_mul(8).max(1);
    while start_char < total_chars {
        let start_byte = char_offsets[start_char];
        let remaining = total_chars - start_char;
        let mut lo = 1usize;
        let mut hi = remaining.min(initial_cap);
        let mut best_len = 1usize;
        let mut best_rendered = None;
        while hi < remaining {
            let end_byte = byte_end(start_char + hi);
            let rendered = render_code(&line[start_byte..end_byte], context)?;
            if estimate_tokens(&rendered) <= max_tokens {
                best_len = hi;
                best_rendered = Some(rendered);
                lo = hi + 1;
                hi = remaining.min(hi.saturating_mul(2));
            } else {
                hi -= 1;
                break;
            }
        }
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let end_byte = byte_end(start_char + mid);
            let rendered = render_code(&line[start_byte..end_byte], context)?;
            if estimate_tokens(&rendered) <= max_tokens {
                best_len = mid;
                best_rendered = Some(rendered);
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        let rendered = match best_rendered {
            Some(rendered) => rendered,
            None => {
                let end_byte = byte_end(start_char + 1);
                render_code(&line[start_byte..end_byte], context)?
            }
        };
        parts.push(rendered);
        start_char += best_len;
    }
    Ok(parts)
}

fn split_code(
    attr: &Attr,
    code: &str,
    max_tokens: usize,
    context: &mut Context,
) -> Result<Vec<String>> {
    let render_code = |body: &str, context: &mut Context| {
        render(vec![Block::code_block(attr.clone(), body.into())], context)
    };
    let mut parts = Vec::new();
    let mut lines: Vec<&str> = Vec::new();
    for line in code.lines() {
        let single = render_code(line, context)?;
        if estimate_tokens(&single) > max_tokens {
            if !lines.is_empty() {
                parts.push(render_code(&lines.join("\n"), context)?);
                lines.clear();
            }
            parts.extend(split_code_line(line, max_tokens, &render_code, context)?);
            continue;
        }
        if !lines.is_empty() {
            let mut candidate = lines.join("\n");
            candidate.push('\n');
            candidate.push_str(line);
            let rendered_candidate = render_code(&candidate, context)?;
            if estimate_tokens(&rendered_candidate) > max_tokens {
                parts.push(render_code(&lines.join("\n"), context)?);
                lines.clear();
            }
        }
        lines.push(line);
    }
    if !lines.is_empty() {
        parts.push(render_code(&lines.join("\n"), context)?);
    }
    Ok(parts)
}

fn split_table(table: &Table, max_tokens: usize, context: &mut Context) -> Result<Vec<String>> {
    let rows: Vec<_> = table
        .bodies
        .iter()
        .flat_map(|body| body.head.iter().chain(body.body.iter()))
        .collect();
    let mut parts = Vec::new();
    let mut group: Vec<weavon_ast::Row> = Vec::new();
    let render_group = |group: Vec<weavon_ast::Row>, context: &mut Context| {
        let mut part = table.clone();
        part.caption = weavon_ast::Caption::default();
        part.foot = weavon_ast::TableFoot::default();
        let mut body = table.bodies.first().cloned().unwrap_or_default();
        body.head.clear();
        body.body = group;
        part.bodies = vec![body];
        render(vec![Block::Table(Box::new(part))], context)
    };
    let push_group = |group: Vec<weavon_ast::Row>,
                      parts: &mut Vec<String>,
                      context: &mut Context|
     -> Result<()> {
        if group.is_empty() {
            return Ok(());
        }
        let rendered = render_group(group.clone(), context)?;
        if estimate_tokens(&rendered) <= max_tokens {
            parts.push(rendered);
        } else {
            parts.extend(split_oversized_table_group(
                table, &group, &rendered, max_tokens, context,
            )?);
        }
        Ok(())
    };
    for row in rows {
        group.push(row.clone());
        if group.len() > 1 {
            let text = render_group(group.clone(), context)?;
            if estimate_tokens(&text) > max_tokens {
                let last = group.pop();
                push_group(std::mem::take(&mut group), &mut parts, context)?;
                group.extend(last);
            }
        }
    }
    push_group(group, &mut parts, context)?;
    Ok(parts)
}

#[cfg(test)]
fn is_pipe_separator_line(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with('|')
        && trimmed.ends_with('|')
        && trimmed.contains('-')
        && trimmed
            .bytes()
            .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
}

fn format_pipe_row(cells: &[String]) -> String {
    let mut out = String::from("| ");
    for (idx, cell) in cells.iter().enumerate() {
        if idx > 0 {
            out.push_str(" | ");
        }
        out.push_str(cell);
    }
    out.push_str(" |");
    out
}

fn format_pipe_separator(cols: usize) -> String {
    let dashes = vec!["---".to_owned(); cols];
    format_pipe_row(&dashes)
}

fn escape_unescaped_pipes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut backslashes = 0usize;
    for ch in text.chars() {
        if ch == '\\' {
            backslashes += 1;
            out.push(ch);
        } else if ch == '|' {
            if backslashes.is_multiple_of(2) {
                out.push('\\');
            }
            out.push('|');
            backslashes = 0;
        } else {
            backslashes = 0;
            out.push(ch);
        }
    }
    out
}

fn render_cell_inline(cell: &weavon_ast::Cell, context: &mut Context) -> Result<String> {
    if cell.content.is_empty() {
        return Ok(String::new());
    }
    let rendered = render(cell.content.clone(), context)?;
    let collapsed = rendered
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Ok(escape_unescaped_pipes(&collapsed))
}

fn split_lines_preserving_breaks(rendered: &str, max_tokens: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    for line in rendered.lines() {
        if estimate_tokens(line) > max_tokens {
            if !current.is_empty() {
                parts.push(std::mem::take(&mut current));
            }
            parts.extend(split_words(line, max_tokens, max_tokens));
            continue;
        }
        if !current.is_empty() {
            let mut candidate = current.clone();
            candidate.push('\n');
            candidate.push_str(line);
            if estimate_tokens(&candidate) > max_tokens {
                parts.push(std::mem::take(&mut current));
            }
        }
        if !current.is_empty() {
            current.push('\n');
        }
        current.push_str(line);
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

/// Splits an oversized table group while preserving header and row structure
/// instead of collapsing table newlines with `split_words`.
fn split_oversized_table_group(
    table: &Table,
    group: &[weavon_ast::Row],
    rendered: &str,
    max_tokens: usize,
    context: &mut Context,
) -> Result<Vec<String>> {
    let mut headers = Vec::new();
    if let Some(head_row) = table.head.rows.first() {
        for cell in &head_row.cells {
            headers.push(render_cell_inline(cell, context)?);
        }
    }
    let mut parsed_rows = Vec::with_capacity(group.len());
    for row in group {
        let mut cells = Vec::with_capacity(row.cells.len());
        for cell in &row.cells {
            cells.push(render_cell_inline(cell, context)?);
        }
        parsed_rows.push(cells);
    }
    let col_count = headers
        .len()
        .max(parsed_rows.iter().map(Vec::len).max().unwrap_or(0));
    if col_count == 0 || headers.is_empty() {
        return Ok(split_lines_preserving_breaks(rendered, max_tokens));
    }
    headers.resize(col_count, String::new());
    let header_block = format!(
        "{}\n{}",
        format_pipe_row(&headers),
        format_pipe_separator(col_count)
    );
    let with_header = |cells: &[String]| format!("{header_block}\n{}", format_pipe_row(cells));
    let mut probe = vec![String::new(); col_count];
    probe[0].push('a');
    if estimate_tokens(&with_header(&probe)) > max_tokens {
        return Ok(split_lines_preserving_breaks(rendered, max_tokens));
    }

    let byte_limit = usize::try_from(context.limits.max_output_size).unwrap_or(usize::MAX);
    let mut total_bytes = 0usize;
    let mut parts = Vec::new();
    let push_part = |part: String,
                     parts: &mut Vec<String>,
                     total_bytes: &mut usize,
                     context: &Context|
     -> Result<()> {
        context.check_deadline()?;
        *total_bytes = total_bytes.saturating_add(part.len());
        if *total_bytes > byte_limit {
            return Err(Error::App(
                format!("The chunks exceed the output limit of {byte_limit} bytes.").into(),
            ));
        }
        parts.push(part);
        Ok(())
    };
    for mut row_cells in parsed_rows {
        row_cells.resize(col_count, String::new());
        let mut current = vec![String::new(); col_count];
        let mut has_content = false;
        let flush = |current: &mut Vec<String>,
                     has_content: &mut bool,
                     parts: &mut Vec<String>,
                     total_bytes: &mut usize,
                     context: &Context|
         -> Result<()> {
            if *has_content {
                push_part(with_header(current), parts, total_bytes, context)?;
                for cell in current.iter_mut() {
                    cell.clear();
                }
                *has_content = false;
            }
            Ok(())
        };
        for (col_idx, cell_text) in row_cells.into_iter().enumerate() {
            let units = markdown_units(&cell_text);
            for unit in units {
                let prev_len = current[col_idx].len();
                if prev_len > 0 {
                    current[col_idx].push(' ');
                }
                current[col_idx].push_str(unit);
                if estimate_tokens(&with_header(&current)) <= max_tokens {
                    has_content = true;
                    continue;
                }
                current[col_idx].truncate(prev_len);
                flush(
                    &mut current,
                    &mut has_content,
                    &mut parts,
                    &mut total_bytes,
                    context,
                )?;
                current[col_idx].push_str(unit);
                if estimate_tokens(&with_header(&current)) <= max_tokens {
                    has_content = true;
                    continue;
                }
                current[col_idx].clear();
                // Split a single oversized token across continuation pipe rows.
                for ch in unit.chars() {
                    let before = current[col_idx].len();
                    current[col_idx].push(ch);
                    if before > 0 && estimate_tokens(&with_header(&current)) > max_tokens {
                        current[col_idx].truncate(before);
                        has_content = true;
                        flush(
                            &mut current,
                            &mut has_content,
                            &mut parts,
                            &mut total_bytes,
                            context,
                        )?;
                        current[col_idx].push(ch);
                    }
                    has_content = true;
                }
            }
        }
        if has_content {
            flush(
                &mut current,
                &mut has_content,
                &mut parts,
                &mut total_bytes,
                context,
            )?;
        } else {
            push_part(with_header(&current), &mut parts, &mut total_bytes, context)?;
        }
    }
    Ok(parts)
}

/// Tokenizes Markdown into whitespace-separated units while keeping complete
/// inline `[label](url)` links and `![alt](url)` images intact as single units.
fn markdown_units(text: &str) -> Vec<&str> {
    let mut units = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && text[i..].starts_with(char::is_whitespace) {
            i += text[i..].chars().next().map_or(1, char::len_utf8);
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        while i < bytes.len() && !text[i..].starts_with(char::is_whitespace) {
            if bytes[i] == b'['
                && let Some(link_end) = match_markdown_link(text, i)
            {
                i = link_end;
                continue;
            }
            i += text[i..].chars().next().map_or(1, char::len_utf8);
        }
        if i > start {
            units.push(&text[start..i]);
        }
    }
    units
}

fn match_markdown_link(text: &str, open_bracket: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(open_bracket) != Some(&b'[') {
        return None;
    }
    let mut depth = 0usize;
    let mut i = open_bracket;
    let mut escaped = false;
    let mut close_bracket = None;
    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if b == b'\\' {
            escaped = true;
            i += 1;
            continue;
        }
        if b == b'[' {
            depth += 1;
        } else if b == b']' {
            depth -= 1;
            if depth == 0 {
                close_bracket = Some(i);
                break;
            }
        } else if b == b'\n' {
            return None;
        }
        i += 1;
    }
    let close_bracket = close_bracket?;
    if bytes.get(close_bracket + 1) != Some(&b'(') {
        return None;
    }
    let mut paren_depth = 0usize;
    let mut j = close_bracket + 1;
    escaped = false;
    while j < bytes.len() {
        let b = bytes[j];
        if escaped {
            escaped = false;
            j += 1;
            continue;
        }
        if b == b'\\' {
            escaped = true;
            j += 1;
            continue;
        }
        if b == b'(' {
            paren_depth += 1;
        } else if b == b')' {
            paren_depth -= 1;
            if paren_depth == 0 {
                return Some(j + 1);
            }
        } else if b == b'\n' {
            return None;
        }
        j += 1;
    }
    None
}

fn split_words(text: &str, target_tokens: usize, unit_max_tokens: usize) -> Vec<String> {
    let target_tokens = target_tokens.max(MIN_TOKENS);
    let unit_max_tokens = unit_max_tokens.max(target_tokens);
    let mut parts = Vec::new();
    let mut current = String::new();
    let words = markdown_units(text).into_iter().flat_map(|unit| {
        if estimate_tokens(unit) > unit_max_tokens {
            split_chars(unit, unit_max_tokens)
        } else {
            vec![unit.to_owned()]
        }
    });
    for word in words {
        let word = word.as_str();
        let candidate = if current.is_empty() {
            word.to_owned()
        } else {
            format!("{current} {word}")
        };
        if !current.is_empty() && estimate_tokens(&candidate) > target_tokens {
            parts.push(std::mem::take(&mut current));
            current = word.to_owned();
        } else {
            current = candidate;
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

/// Returns the text of the metadata fields that are not maps.
fn plain_metadata(meta: &Meta) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (key, value) in &meta.0 {
        if let Some(text) = meta_text(value)
            && !text.is_empty()
        {
            out.insert(key.to_string(), text);
        }
    }
    out
}

struct Builder {
    options: ChunkOptions,
    max_tokens: usize,
    metadata: BTreeMap<String, String>,
    chunks: Vec<DocChunk>,
    current: Vec<Piece>,
    current_tokens: usize,
    /// The heading path at the current block.
    path: Vec<String>,
    /// The heading path of the open chunk.
    chunk_path: Vec<String>,
    /// The bytes of the closed chunks, with their metadata and heading paths.
    bytes: usize,
    /// The output limit of the context.
    limit: usize,
    /// The bytes of the metadata keys and values in each chunk.
    metadata_bytes: usize,
}

/// The bytes that each chunk adds for its numbers and JSON field names.
const CHUNK_OVERHEAD: usize = 128;

impl Builder {
    fn would_exceed(&self, piece: &Piece) -> bool {
        if self.current.is_empty() {
            return false;
        }
        if self.current_tokens + piece.tokens > self.max_tokens {
            return true;
        }
        let mut joined = self
            .current
            .iter()
            .map(|p| p.markdown.as_str())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        if !piece.markdown.is_empty() {
            if !joined.is_empty() {
                joined.push_str("\n\n");
            }
            joined.push_str(&piece.markdown);
        }
        estimate_tokens(&joined) > self.max_tokens
    }

    fn push(&mut self, piece: Piece, context: &Context) -> Result<()> {
        if self.would_exceed(&piece) {
            self.flush(true, context)?;
            if self.would_exceed(&piece) {
                self.current.clear();
                self.current_tokens = 0;
            }
        }
        if self.current.is_empty() {
            self.chunk_path = self.path.clone();
        }
        self.current_tokens += piece.tokens;
        self.current.push(piece);
        Ok(())
    }

    /// Closes the open chunk. With `overlap`, the next chunk starts with the
    /// end of the closed chunk. Fails when the chunks pass the output limit
    /// or when the context stops the conversion.
    fn flush(&mut self, overlap: bool, context: &Context) -> Result<()> {
        if self.current.is_empty() {
            return Ok(());
        }
        context.check_deadline()?;
        let pieces = std::mem::take(&mut self.current);
        self.current_tokens = 0;
        let markdown = pieces
            .iter()
            .map(|piece| piece.markdown.as_str())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        let path_bytes: usize = self.chunk_path.iter().map(String::len).sum();
        self.bytes = self
            .bytes
            .saturating_add(markdown.len())
            .saturating_add(path_bytes)
            .saturating_add(self.metadata_bytes)
            .saturating_add(CHUNK_OVERHEAD);
        if self.bytes > self.limit {
            return Err(Error::App(
                format!(
                    "The chunks exceed the output limit of {} bytes.",
                    self.limit
                )
                .into(),
            ));
        }
        let block_start = pieces.first().map_or(0, |piece| piece.top);
        let block_end = pieces.last().map_or(0, |piece| piece.top + 1);
        self.chunks.push(DocChunk {
            index: self.chunks.len(),
            heading_path: self.chunk_path.clone(),
            token_estimate: estimate_tokens(&markdown),
            char_count: markdown.chars().count(),
            markdown,
            block_start,
            block_end,
            metadata: self.metadata.clone(),
        });
        if overlap && self.options.overlap_tokens > 0 {
            for piece in self.overlap(&pieces) {
                self.current_tokens += piece.tokens;
                self.current.push(piece);
            }
        }
        Ok(())
    }

    /// Returns the end of a closed chunk for the start of the next chunk:
    /// whole blocks up to `overlap_tokens`, or the last words of a
    /// paragraph-like block.
    fn overlap(&self, pieces: &[Piece]) -> Vec<Piece> {
        let limit = self.options.overlap_tokens.min(self.max_tokens / 2);
        let mut taken = Vec::new();
        let mut tokens = 0;
        for piece in pieces.iter().rev() {
            if tokens + piece.tokens > limit {
                break;
            }
            tokens += piece.tokens;
            taken.push(Piece {
                top: piece.top,
                markdown: piece.markdown.clone(),
                tokens: piece.tokens,
                textual: piece.textual,
            });
        }
        if taken.is_empty()
            && let Some(last) = pieces.last()
            && last.textual
            && limit > 0
        {
            let words: Vec<&str> = markdown_units(&last.markdown);
            let mut start = words.len();
            while start > 0
                && estimate_tokens(&words.get(start - 1..).unwrap_or_default().join(" ")) <= limit
            {
                start -= 1;
            }
            if start < words.len() {
                let markdown = words.get(start..).unwrap_or_default().join(" ");
                taken.push(Piece {
                    top: last.top,
                    tokens: estimate_tokens(&markdown),
                    markdown,
                    textual: true,
                });
            }
        }
        taken.reverse();
        taken
    }
}

/// Writes chunks as JSON Lines: one JSON object (RFC 8259) on each line.
///
/// The keys are `index`, `heading_path`, `markdown`, `token_estimate`,
/// `char_count`, `block_start`, `block_end` and `metadata`, in this order.
pub fn chunks_to_jsonl(chunks: &[DocChunk]) -> String {
    let mut out = String::new();
    for chunk in chunks {
        out.push_str(&format!("{{\"index\":{},\"heading_path\":[", chunk.index));
        for (index, heading) in chunk.heading_path.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            push_json_string(&mut out, heading);
        }
        out.push_str("],\"markdown\":");
        push_json_string(&mut out, &chunk.markdown);
        out.push_str(&format!(
            ",\"token_estimate\":{},\"char_count\":{},\"block_start\":{},\"block_end\":{},\"metadata\":{{",
            chunk.token_estimate, chunk.char_count, chunk.block_start, chunk.block_end
        ));
        for (index, (key, value)) in chunk.metadata.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            push_json_string(&mut out, key);
            out.push(':');
            push_json_string(&mut out, value);
        }
        out.push_str("}}\n");
    }
    out
}

/// Appends a JSON string literal with the escapes of RFC 8259.
fn push_json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// One page of a site for [`render_llms_txt`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmsEntry {
    /// The page title.
    pub title: String,
    /// The page URL.
    pub url: String,
    /// A short description of the page.
    pub description: Option<String>,
    /// The page content as clean Markdown.
    pub markdown: String,
}

/// Writes `llms.txt` and `llms-full.txt` for a site, and returns them in
/// this order.
///
/// `llms.txt` has the site title as a level 1 heading, the description as
/// a block quote, and a link list of the pages. `llms-full.txt` has the same
/// start and then the full Markdown of each page.
pub fn render_llms_txt(
    site_title: &str,
    site_description: Option<&str>,
    entries: &[LlmsEntry],
) -> (String, String) {
    let mut head = format!("# {}\n", one_line(site_title));
    if let Some(description) = site_description.filter(|d| !d.trim().is_empty()) {
        head.push_str(&format!("\n> {}\n", one_line(description)));
    }
    let mut index = head.clone();
    if !entries.is_empty() {
        index.push_str("\n## Pages\n\n");
        for entry in entries {
            index.push_str(&format!("- [{}]({})", one_line(&entry.title), entry.url));
            if let Some(description) = entry
                .description
                .as_deref()
                .filter(|d| !d.trim().is_empty())
            {
                index.push_str(&format!(": {}", one_line(description)));
            }
            index.push('\n');
        }
    }
    let mut full = head;
    for entry in entries {
        full.push_str(&format!(
            "\n---\n\n## {}\n\nSource: {}\n\n",
            one_line(&entry.title),
            entry.url
        ));
        let body = entry.markdown.trim();
        if !body.is_empty() {
            full.push_str(body);
            full.push('\n');
        }
    }
    (index, full)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests;
