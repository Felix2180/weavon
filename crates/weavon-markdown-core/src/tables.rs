//! The table parser of the Markdown reader: simple, multiline, grid and pipe tables.

use crate::block::{Ln, Parser, SPACE, ends_with_escape, is_hrule};
use weavon_core::{Extension, Extensions};

use weavon_ast::{
    Alignment, Attr, Block, Caption, Cell, ColSpec, ColWidth, Inline, Row, Table, TableBody,
    TableFoot, TableHead,
};

/// The callbacks that the main parser gives to the table parser.
pub trait CellParser {
    /// Parses the inline content of a cell or a caption. The text is raw Markdown and can contain newlines.
    fn inlines(&mut self, text: &str) -> Vec<Inline>;
    /// Parses already-trimmed cell text, optionally known to contain no backslashes.
    fn plain_trimmed_inlines(&mut self, trimmed: &str, _no_backslash: bool) -> Vec<Inline> {
        self.inlines(trimmed)
    }
    /// Parses the block content of a grid table cell. The text is raw Markdown with the cell indentation removed.
    fn blocks(&mut self, text: &str) -> Vec<Block>;
    /// Parses an attribute text such as `{#id .class key=value}` (with the braces). Returns None when the text is not valid attributes.
    fn attributes(&mut self, text: &str) -> Option<Attr>;
    /// Returns `false` once the parser deadline or an abort condition has tripped.
    fn can_read(&mut self) -> bool {
        true
    }
    /// The largest number of cells of one grid table.
    fn max_table_cells(&self) -> usize {
        usize::MAX
    }
    /// Stops the read with an error: a table is larger than `max_table_cells`.
    fn fail(&mut self, _message: String) {}
    /// Marks that the enclosing top-level block requires phase-2 processing.
    fn mark_phase2(&mut self) {}
}

pub struct TableOptions {
    pub extensions: Extensions,
    pub columns: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ColdTableForm {
    Grid,
    MultilineHeader,
    Simple,
    MultilineHeadless,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TableForm {
    Grid,
    MultilineHeader,
    Simple,
    MultilineHeadless,
    Pipe,
}

const TABLE_FORMS: [(TableForm, Extension); 5] = [
    (TableForm::Grid, Extension::GridTables),
    (TableForm::MultilineHeader, Extension::MultilineTables),
    (TableForm::Simple, Extension::SimpleTables),
    (TableForm::MultilineHeadless, Extension::MultilineTables),
    (TableForm::Pipe, Extension::PipeTables),
];

/// Callback for cold (non-pipe) table parsers supplied by `weavon-markdown`.
pub type ColdTableFn<L, P> =
    fn(ColdTableForm, &[L], &TableOptions, &mut P) -> Option<(Parts, usize)>;

/// Tries to parse a table at the start of `lines`.
/// `lines` are the remaining lines of the current block container, which the parse reads in place. Each line has no newline at the end; tabs are already expanded to spaces.
/// A caption line before the table (`Table: ...` or `: ...`) is part of the table.
/// Returns the table block and the number of lines that it uses (including the caption and the blank line after a caption or a table when Pandoc uses it), or None when no table starts here.
pub fn parse_table_with<L: AsRef<str>, P: CellParser>(
    lines: &[L],
    options: &TableOptions,
    parser: &mut P,
    cold: ColdTableFn<L, P>,
) -> Option<(Block, usize)> {
    let mut forms = TABLE_FORMS
        .into_iter()
        .filter_map(|(form, extension)| options.extensions.contains(extension).then_some(form))
        .peekable();
    forms.peek()?;
    let lines = table_candidate(lines)?;
    let captions = options.extensions.contains(Extension::TableCaptions);
    let mut pos = 0;
    let mut caption_text = None;
    if captions && let Some((text, used)) = caption_at(lines) {
        let after = used + count_blank(rest(lines, used));
        if after == used {
            return None;
        }
        caption_text = Some(text);
        pos = after;
    }
    let body = rest(lines, pos);
    let b0 = body
        .first()
        .and_then(|l| {
            let s = l.as_ref();
            s.as_bytes().get(indent(s)).copied()
        })
        .unwrap_or(0);
    let b1 = body
        .get(1)
        .and_then(|l| {
            let s = l.as_ref();
            s.as_bytes().get(indent(s)).copied()
        })
        .unwrap_or(0);
    let (form, (parts, used)) = forms.find_map(|form| {
        let found = match form {
            TableForm::Grid if b0 == b'+' => cold(ColdTableForm::Grid, body, options, parser),
            TableForm::MultilineHeader if b0 == b'-' => {
                cold(ColdTableForm::MultilineHeader, body, options, parser)
            }
            TableForm::Simple if b0 == b'-' || b1 == b'-' => {
                cold(ColdTableForm::Simple, body, options, parser)
            }
            TableForm::MultilineHeadless if b0 == b'-' => {
                cold(ColdTableForm::MultilineHeadless, body, options, parser)
            }
            TableForm::Pipe if matches!(b1, b'|' | b'-' | b':' | b'+') => {
                pipe_table(body, options, parser)
            }
            _ => None,
        };
        found.map(|parts| (form, parts))
    })?;
    pos += used;
    pos += count_blank(rest(lines, pos));
    if caption_text.is_none()
        && captions
        && let Some((text, used)) = caption_at(rest(lines, pos))
    {
        caption_text = Some(text);
        pos += used;
        pos += count_blank(rest(lines, pos));
    }
    let (mut attr, caption) = build_caption(caption_text.as_deref(), options, parser);
    if form == TableForm::Grid {
        parser.mark_phase2();
        attr.attributes
            .push((GRID_MARK.into(), weavon_ast::Text::default()));
    }
    let empty_head = parts
        .head
        .iter()
        .all(|row| row.cells.iter().all(|cell| cell.content.is_empty()));
    let head_rows = if empty_head { Vec::new() } else { parts.head };
    let table = Table {
        attr,
        caption,
        col_specs: parts.col_specs,
        head: TableHead {
            attr: Attr::default(),
            rows: head_rows,
        },
        bodies: vec![TableBody {
            attr: Attr::default(),
            row_head_columns: 0,
            head: Vec::new(),
            body: parts.body,
        }],
        foot: TableFoot {
            attr: Attr::default(),
            rows: parts.foot,
        },
    };
    Some((Block::Table(Box::new(table)), pos))
}

/// The parts of a parsed table, before the caption is added.
pub struct Parts {
    /// One specification for each column.
    pub col_specs: Vec<ColSpec>,
    /// The head rows.
    pub head: Vec<Row>,
    /// The body rows.
    pub body: Vec<Row>,
    /// The foot rows.
    pub foot: Vec<Row>,
}

/// The hidden attribute of a grid table. A cell of a grid table holds blocks,
/// so an image alone in it is a figure; the resolve step removes the mark.
pub const GRID_MARK: &str = "\u{0}grid";

pub fn trim_space(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut lo = 0;
    while lo < bytes.len() && matches!(bytes[lo], b' ' | b'\t' | b'\n' | b'\r') {
        lo += 1;
    }
    let mut hi = bytes.len();
    while hi > lo && matches!(bytes[hi - 1], b' ' | b'\t' | b'\n' | b'\r') {
        hi -= 1;
    }
    s.get(lo..hi).unwrap_or("")
}

fn table_candidate<L: AsRef<str>>(lines: &[L]) -> Option<&[L]> {
    let is_dashes = |line: &L| {
        let bytes = trim_space(line.as_ref()).as_bytes();
        !bytes.is_empty()
            && matches!(bytes[0], b'-' | b':')
            && bytes.iter().all(|&b| matches!(b, b'-' | b' ' | b':'))
    };
    let first = lines.first()?;
    let text = first.as_ref();
    let trimmed = trim_space(text);
    let dash_start = is_dashes(first);
    let caption_first = caption_prefix(trimmed).is_some();
    if !(dash_start
        || text.as_bytes().contains(&b'|')
        || trimmed.starts_with('+')
        || caption_first
        || lines.get(1).is_some_and(is_dashes))
    {
        return None;
    }
    if dash_start {
        return Some(lines);
    }
    let paragraph = |line: &&L| !is_blank(line.as_ref());
    let end = lines.iter().take_while(paragraph).count();
    let next = end + count_blank(rest(lines, end));
    if caption_first && lines.get(next).is_some_and(is_dashes) {
        return Some(lines);
    }
    let end = next + rest(lines, next).iter().take_while(paragraph).count();
    lines.get(..(end + 1).min(lines.len()))
}

/// Returns the lines from `start`, or no lines when `start` is past the end.
pub fn rest<L>(lines: &[L], start: usize) -> &[L] {
    lines.get(start..).unwrap_or(&[])
}

/// Returns true when the line has only spaces.
pub fn is_blank(line: &str) -> bool {
    line.trim_matches(SPACE).is_empty()
}

/// Counts the blank lines at the start of `lines`.
pub fn count_blank<L: AsRef<str>>(lines: &[L]) -> usize {
    lines
        .iter()
        .take_while(|line| is_blank(line.as_ref()))
        .count()
}

/// Counts the leading spaces of a line.
pub fn indent(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ').count()
}

/// Finds a caption paragraph at the start of `lines`. Returns the caption text and the number of lines.
fn caption_at<L: AsRef<str>>(lines: &[L]) -> Option<(String, usize)> {
    let first = lines.first()?.as_ref();
    if indent(first) > 3 {
        return None;
    }
    let body = first.trim_start_matches(SPACE);
    if body.starts_with(":::") {
        return None;
    }
    let text = caption_prefix(body)?;
    // Spaces at the end of a line stay: two of them make a line break.
    let mut parts = vec![text.trim_start_matches(SPACE)];
    let mut used = 1;
    for line in rest(lines, 1) {
        let line = line.as_ref();
        if is_blank(line) {
            break;
        }
        parts.push(line.trim_start_matches(SPACE));
        used += 1;
    }
    Some((parts.join("\n").trim_matches(SPACE).to_string(), used))
}

fn caption_prefix(text: &str) -> Option<&str> {
    text.strip_prefix("Table:")
        .or_else(|| text.strip_prefix("table:"))
        .or_else(|| text.strip_prefix(':'))
}

/// Builds the table attributes and the caption from the caption text.
fn build_caption(
    text: Option<&str>,
    options: &TableOptions,
    parser: &mut dyn CellParser,
) -> (Attr, Caption) {
    let Some(text) = text else {
        return (Attr::default(), Caption::default());
    };
    let (text, attr) = if options.extensions.contains(Extension::TableAttributes) {
        split_attributes(text, parser)
    } else {
        (text, Attr::default())
    };
    let caption = if text.is_empty() {
        Caption::default()
    } else {
        Caption {
            short: None,
            long: vec![Block::Plain(parser.inlines(text))],
        }
    };
    (attr, caption)
}

/// Splits valid `{...}` attributes from the end of a caption text.
fn split_attributes<'a>(text: &'a str, parser: &mut dyn CellParser) -> (&'a str, Attr) {
    if text.ends_with('}') {
        for (index, _) in text.match_indices('{') {
            let Some(candidate) = text.get(index..) else {
                continue;
            };
            if let Some(attr) = parser.attributes(candidate) {
                let before = text.get(..index).unwrap_or("").trim_end_matches(SPACE);
                return (before, attr);
            }
        }
    }
    (text, Attr::default())
}

/// Small inline buffer for pipe-table columns/cells so tables with `<= 16`
/// columns never heap-allocate temporary column vectors.
pub enum SmallBuf<T: Copy> {
    Inline { buf: [T; 16], len: usize },
    Heap(Vec<T>),
}

impl<T: Copy> SmallBuf<T> {
    pub fn new(zero: T) -> Self {
        SmallBuf::Inline {
            buf: [zero; 16],
            len: 0,
        }
    }

    fn clear(&mut self) {
        match self {
            SmallBuf::Inline { len, .. } => *len = 0,
            SmallBuf::Heap(v) => v.clear(),
        }
    }

    fn push(&mut self, value: T) {
        match self {
            SmallBuf::Inline { buf, len } => {
                if *len < buf.len() {
                    buf[*len] = value;
                    *len += 1;
                } else {
                    let mut v = Vec::with_capacity(32);
                    v.extend_from_slice(&buf[..*len]);
                    v.push(value);
                    *self = SmallBuf::Heap(v);
                }
            }
            SmallBuf::Heap(v) => v.push(value),
        }
    }

    fn remove_first(&mut self) {
        match self {
            SmallBuf::Inline { buf, len } if *len > 0 => {
                buf.copy_within(1..*len, 0);
                *len -= 1;
            }
            SmallBuf::Inline { .. } => {}
            SmallBuf::Heap(v) if !v.is_empty() => {
                v.remove(0);
            }
            SmallBuf::Heap(_) => {}
        }
    }

    fn pop(&mut self) {
        match self {
            SmallBuf::Inline { len, .. } if *len > 0 => *len -= 1,
            SmallBuf::Inline { .. } => {}
            SmallBuf::Heap(v) => {
                v.pop();
            }
        }
    }

    pub fn as_slice(&self) -> &[T] {
        match self {
            SmallBuf::Inline { buf, len } => &buf[..*len],
            SmallBuf::Heap(v) => v.as_slice(),
        }
    }
}

/// Single-pass fast splitter for short (`<= 256` bytes) pipe rows free of
/// escapes, code spans, `$` (when `tex_math_dollars` is enabled), and `<`
/// (when `raw_html` is enabled).
/// Returns `Some(true)` if pipes were found, `Some(false)` if no pipe was
/// present, or `None` if a special byte requires the full `split_pipes` path.
fn split_pipes_plain(
    line: &str,
    raw_html: bool,
    tex_math_dollars: bool,
    out: &mut SmallBuf<(usize, usize)>,
) -> Option<bool> {
    let bytes = line.as_bytes();
    if bytes.len() > 256 {
        return None;
    }
    out.clear();
    let mut cell_start = 0usize;
    let mut pipes = 0usize;
    for (index, &b) in bytes.iter().enumerate() {
        match b {
            b'|' => {
                pipes += 1;
                out.push((cell_start, index));
                cell_start = index + 1;
            }
            b'\\' | b'`' => return None,
            b'<' if raw_html => return None,
            b'$' if tex_math_dollars => return None,
            _ => {}
        }
    }
    crate::step(bytes.len());
    if pipes == 0 {
        return Some(false);
    }
    out.push((cell_start, line.len()));
    if out
        .as_slice()
        .first()
        .is_some_and(|&(s, e)| is_blank(line.get(s..e).unwrap_or("")))
    {
        out.remove_first();
    }
    if out
        .as_slice()
        .last()
        .is_some_and(|&(s, e)| is_blank(line.get(s..e).unwrap_or("")))
    {
        out.pop();
    }
    Some(true)
}

/// Splits a pipe table row at the pipes that are not escaped and not inside a
/// code span, TeX math span, or raw HTML tag/comment/processing instruction,
/// writing cell byte ranges `(start, end)` into `out`. Returns `false` when
/// the line has no such pipe.
pub fn split_pipes<P: CellParser>(
    line: &str,
    extensions: Extensions,
    parser: &mut P,
    out: &mut SmallBuf<(usize, usize)>,
) -> bool {
    if !parser.can_read() {
        out.clear();
        return false;
    }
    let raw_html = extensions.contains(Extension::RawHtml);
    let tex_math_dollars = extensions.contains(Extension::TexMathDollars);
    let tex_math_single = extensions.contains(Extension::TexMathSingleBackslash);
    let tex_math_double = extensions.contains(Extension::TexMathDoubleBackslash);
    if let Some(found) = split_pipes_plain(line, raw_html, tex_math_dollars, out) {
        return found;
    }
    out.clear();
    let bytes = line.as_bytes();
    let mut cell_start = 0usize;
    let mut pipes = 0usize;
    {
        let mut index = 0usize;
        let mut no_more_gt = false;
        let mut next_gt = 0usize;
        let mut no_more_comment_end = false;
        let mut no_more_dquote = false;
        let mut no_more_squote = false;
        let mut no_more_double_dollar = false;
        let mut inline_dollar_cache: Option<InlineDollarCache> = None;
        let mut no_more_bs_paren = false;
        let mut no_more_bs_bracket = false;
        let mut iter_steps = 0usize;
        while let Some(&b) = bytes.get(index) {
            crate::step(1);
            if (iter_steps & 255) == 0 && !parser.can_read() {
                return false;
            }
            iter_steps += 1;
            match b {
                b'\\' => {
                    if tex_math_double
                        && bytes.get(index + 1) == Some(&b'\\')
                        && let Some(&open @ (b'(' | b'[')) = bytes.get(index + 2)
                    {
                        let close = if open == b'(' { b')' } else { b']' };
                        let no_more = if open == b'(' {
                            &mut no_more_bs_paren
                        } else {
                            &mut no_more_bs_bracket
                        };
                        if !*no_more {
                            match closing_backslash_math(bytes, index + 3, 2, close, parser) {
                                Ok(Some(end)) => {
                                    index = end;
                                    continue;
                                }
                                Ok(None) => *no_more = true,
                                Err(()) => return false,
                            }
                        }
                    } else if tex_math_single
                        && let Some(&open @ (b'(' | b'[')) = bytes.get(index + 1)
                    {
                        let close = if open == b'(' { b')' } else { b']' };
                        let no_more = if open == b'(' {
                            &mut no_more_bs_paren
                        } else {
                            &mut no_more_bs_bracket
                        };
                        if !*no_more {
                            match closing_backslash_math(bytes, index + 2, 1, close, parser) {
                                Ok(Some(end)) => {
                                    index = end;
                                    continue;
                                }
                                Ok(None) => *no_more = true,
                                Err(()) => return false,
                            }
                        }
                    }
                    index += 1;
                    if let Some(ch) = line.get(index..).and_then(|s| s.chars().next()) {
                        index += ch.len_utf8();
                    }
                }
                b'`' => {
                    let mut run = 1;
                    while bytes.get(index + run) == Some(&b'`') {
                        run += 1;
                        if (run & 255) == 0 && !parser.can_read() {
                            return false;
                        }
                    }
                    match closing_backticks(bytes, index + run, run, parser) {
                        Ok(Some(close)) => index = close + run,
                        Ok(None) => index += run,
                        Err(()) => return false,
                    }
                }
                b'$' if tex_math_dollars => {
                    if bytes.get(index + 1) == Some(&b'$') {
                        if !no_more_double_dollar {
                            match closing_double_dollar(bytes, index + 2, parser) {
                                Ok(Some(end)) => {
                                    index = end;
                                    continue;
                                }
                                Ok(None) => {
                                    if bytes.get(index + 2..index + 4) != Some(b"$$") {
                                        no_more_double_dollar = true;
                                    }
                                }
                                Err(()) => return false,
                            }
                        }
                        index += 1;
                    } else {
                        match closing_inline_dollar(
                            line,
                            index + 1,
                            &mut inline_dollar_cache,
                            parser,
                        ) {
                            Ok(Some(end)) => index = end,
                            Ok(None) => index += 1,
                            Err(()) => return false,
                        }
                    }
                }
                b'<' if raw_html => {
                    if !no_more_gt
                        && bytes.get(index + 1) == Some(&b'?')
                        && bytes.get(index + 2).is_some_and(u8::is_ascii_alphabetic)
                    {
                        if let Some(rest) = bytes.get(index + 3..) {
                            match find_gt_checked(rest, parser) {
                                Ok(Some(end)) => {
                                    crate::step(end + 1);
                                    index += 4 + end;
                                }
                                Ok(None) => {
                                    crate::step(rest.len());
                                    no_more_gt = true;
                                    index += 1;
                                }
                                Err(()) => return false,
                            }
                        } else {
                            index += 1;
                        }
                    } else if !no_more_comment_end
                        && bytes.get(index..index + 4) == Some(b"<!--")
                        && bytes.get(index + 4) != Some(&b'>')
                        && bytes.get(index + 4..index + 6) != Some(b"->")
                    {
                        match find_comment_end_checked(bytes, index + 4, parser) {
                            Ok(Some(end)) => index = end,
                            Ok(None) => {
                                no_more_comment_end = true;
                                index += 1;
                            }
                            Err(()) => return false,
                        }
                    } else if !no_more_gt {
                        match html_tag_end_checked(
                            line,
                            index,
                            &mut no_more_gt,
                            &mut next_gt,
                            &mut no_more_dquote,
                            &mut no_more_squote,
                            parser,
                        ) {
                            Ok(Some(end)) => index = end,
                            Ok(None) => index += 1,
                            Err(()) => return false,
                        }
                    } else {
                        index += 1;
                    }
                }
                b'|' => {
                    pipes += 1;
                    out.push((cell_start, index));
                    index += 1;
                    cell_start = index;
                }
                _ => {
                    index += 1;
                }
            }
        }
    }
    if pipes == 0 {
        return false;
    }
    out.push((cell_start, line.len()));
    if out
        .as_slice()
        .first()
        .is_some_and(|&(s, e)| is_blank(line.get(s..e).unwrap_or("")))
    {
        out.remove_first();
    }
    if out
        .as_slice()
        .last()
        .is_some_and(|&(s, e)| is_blank(line.get(s..e).unwrap_or("")))
    {
        out.pop();
    }
    true
}

/// Scans `bytes` starting at `from` for the end of `<!-- ... -->` (`-->`),
/// returning the exclusive byte index after `-->`.
fn find_comment_end_checked(
    bytes: &[u8],
    from: usize,
    parser: &mut dyn CellParser,
) -> Result<Option<usize>, ()> {
    let mut offset = from;
    while offset + 2 < bytes.len() {
        if !parser.can_read() {
            return Err(());
        }
        let end = (offset + 256).min(bytes.len());
        let search_end = (end + 2).min(bytes.len());
        let window = &bytes[offset..search_end];
        let mut i = 0;
        while i + 2 < window.len() {
            if window[i] == b'-' && window[i + 1] == b'-' && window[i + 2] == b'>' {
                crate::step(offset - from + i + 3);
                return Ok(Some(offset + i + 3));
            }
            i += 1;
        }
        offset = end;
    }
    crate::step(bytes.len().saturating_sub(from));
    Ok(None)
}

/// Scans `bytes` starting at `from` for the next unescaped `$$` closing a
/// display-math span, returning the exclusive byte index after `$$`.
fn closing_double_dollar(
    bytes: &[u8],
    from: usize,
    parser: &mut dyn CellParser,
) -> Result<Option<usize>, ()> {
    let mut p = from;
    let mut steps = 0usize;
    while p + 1 < bytes.len() {
        if (steps & 255) == 0 && !parser.can_read() {
            return Err(());
        }
        steps += 1;
        crate::step(1);
        match bytes[p] {
            b'\\' => {
                p = (p + 2).min(bytes.len());
            }
            b'$' if bytes[p + 1] == b'$' => {
                return Ok((p > from).then_some(p + 2));
            }
            _ => p += 1,
        }
    }
    Ok(None)
}

/// Per-line index built lazily on the first `{` seen inside inline `$...$`
/// math so nested braces and repeated unclosed `$` runs scan in O(N) total.
struct InlineDollarCache {
    /// For each unescaped `{` byte offset `p`, stores `(close_rbrace + 1) as u32`
    /// (`0` when unmatched).
    close_brace: Vec<u32>,
    /// Non-`$` byte offsets at brace depth 0 already visited by an earlier scan.
    dead: Vec<bool>,
}

impl InlineDollarCache {
    fn build(line: &str, parser: &mut dyn CellParser) -> Result<Self, ()> {
        let bytes = line.as_bytes();
        let mut close_brace = vec![0u32; bytes.len()];
        let mut stack: Vec<usize> = Vec::new();
        let mut p = 0usize;
        let mut steps = 0usize;
        while p < bytes.len() {
            if (steps & 255) == 0 && !parser.can_read() {
                return Err(());
            }
            steps += 1;
            crate::step(1);
            match bytes[p] {
                b'\\' => {
                    p += 1;
                    if let Some(ch) = line.get(p..).and_then(|s| s.chars().next()) {
                        p += ch.len_utf8();
                    }
                }
                b'%' => {
                    // A TeX comment runs to end-of-line (even inside `{...}`), so any
                    // currently open `{` is unclosed on this single-line pipe-table row;
                    // cells later on the row can still have balanced `{...}` of their own.
                    stack.clear();
                    p += 1;
                }
                b'{' => {
                    stack.push(p);
                    p += 1;
                }
                b'}' => {
                    if let Some(open) = stack.pop() {
                        close_brace[open] = u32::try_from(p + 1).unwrap_or(0);
                    }
                    p += 1;
                }
                _ => p += 1,
            }
        }
        Ok(Self {
            close_brace,
            dead: vec![false; bytes.len()],
        })
    }
}

/// Scans `line` starting at `from` (the byte right after opening `$`) for a
/// matching inline-math closing `$`, matching Pandoc's `tex_math_dollars`
/// rules (no space after opener, no unescaped space before closer, no ASCII
/// digit after closer, balanced `{...}` groups, `%` comments, `\` escapes).
/// Returns the exclusive byte index after the closing `$`.
fn closing_inline_dollar(
    line: &str,
    from: usize,
    cache: &mut Option<InlineDollarCache>,
    parser: &mut dyn CellParser,
) -> Result<Option<usize>, ()> {
    let bytes = line.as_bytes();
    let Some(first) = line.get(from..).and_then(|s| s.chars().next()) else {
        return Ok(None);
    };
    if first.is_whitespace() {
        return Ok(None);
    }
    let mut p = from;
    let mut after_escape = false;
    let mut steps = 0usize;
    while p < bytes.len() {
        if (steps & 255) == 0 && !parser.can_read() {
            return Err(());
        }
        steps += 1;
        crate::step(1);
        let b = bytes[p];
        if b != b'$'
            && let Some(c) = cache.as_mut()
        {
            if c.dead[p] {
                return Ok(None);
            }
            c.dead[p] = true;
        }
        match b {
            b'\\' => {
                p += 1;
                if let Some(ch) = line.get(p..).and_then(|s| s.chars().next()) {
                    p += ch.len_utf8();
                }
                after_escape = true;
            }
            b'%' => {
                after_escape = false;
                if let Some(rel) = bytes[p + 1..].iter().position(|&ch| ch == b'\n') {
                    p += 1 + rel + 1;
                } else {
                    return Ok(None);
                }
            }
            b'{' => {
                let c = match cache.as_mut() {
                    Some(c) => c,
                    None => cache.insert(InlineDollarCache::build(line, parser)?),
                };
                c.dead[p] = true;
                let next = c.close_brace[p] as usize;
                if next == 0 {
                    return Ok(None);
                }
                p = next;
                after_escape = false;
            }
            b'$' => {
                if p == from {
                    return Ok(None);
                }
                let before = line.get(..p).and_then(|s| s.chars().next_back());
                if (!after_escape && before.is_some_and(char::is_whitespace))
                    || bytes.get(p + 1).is_some_and(u8::is_ascii_digit)
                {
                    return Ok(None);
                }
                return Ok(Some(p + 1));
            }
            _ => {
                p += 1;
                after_escape = false;
            }
        }
    }
    Ok(None)
}

/// Scans `bytes` starting at `from` for the closing `\)` / `\]` (`slashes == 1`)
/// or `\\)` / `\\]` (`slashes == 2`), returning the exclusive byte index after it.
fn closing_backslash_math(
    bytes: &[u8],
    from: usize,
    slashes: usize,
    close: u8,
    parser: &mut dyn CellParser,
) -> Result<Option<usize>, ()> {
    let mut p = from;
    let mut steps = 0usize;
    while p + slashes < bytes.len() {
        if (steps & 255) == 0 && !parser.can_read() {
            return Err(());
        }
        steps += 1;
        crate::step(1);
        if bytes[p] == b'\\' {
            if slashes == 1 {
                if bytes[p + 1] == close {
                    return Ok(Some(p + 2));
                }
                p = (p + 2).min(bytes.len());
            } else if bytes.get(p + 1) == Some(&b'\\') && bytes.get(p + 2) == Some(&close) {
                return Ok(Some(p + 3));
            } else {
                p = (p + 2).min(bytes.len());
            }
        } else {
            p += 1;
        }
    }
    Ok(None)
}

/// Scans a byte slice for `needle` in 256-byte chunks with `can_read()` checks.
fn find_byte_checked(
    bytes: &[u8],
    from: usize,
    needle: u8,
    parser: &mut dyn CellParser,
) -> Result<Option<usize>, ()> {
    let mut offset = from;
    while offset < bytes.len() {
        if !parser.can_read() {
            return Err(());
        }
        let end = (offset + 256).min(bytes.len());
        if let Some(rel) = bytes[offset..end].iter().position(|&ch| ch == needle) {
            crate::step(offset - from + rel + 1);
            return Ok(Some(offset + rel));
        }
        offset = end;
    }
    crate::step(bytes.len().saturating_sub(from));
    Ok(None)
}

/// Returns the exclusive byte end of a complete HTML opening or closing tag at
/// `start`, using the same grammar as `html_tag_len` (including single- and
/// double-quoted attribute values that may contain `|` or `>`).
fn html_tag_end_checked(
    line: &str,
    start: usize,
    no_more_gt: &mut bool,
    next_gt: &mut usize,
    no_more_dquote: &mut bool,
    no_more_squote: &mut bool,
    parser: &mut dyn CellParser,
) -> Result<Option<usize>, ()> {
    let rest = line.get(start..).unwrap_or("");
    let Some(after_lt) = rest.strip_prefix('<') else {
        return Ok(None);
    };
    let (closing, body) = match after_lt.strip_prefix('/') {
        Some(b) => (true, b),
        None => (false, after_lt),
    };
    let name_end = body
        .char_indices()
        .take_while(|(_, c)| c.is_alphanumeric() || matches!(c, '-' | ':' | '_'))
        .last()
        .map_or(0, |(i, c)| i + c.len_utf8());
    let Some(name) = body.get(..name_end) else {
        return Ok(None);
    };
    if !name.starts_with(char::is_alphabetic)
        || name.ends_with(':')
        || !matches!(
            body.get(name_end..).and_then(|s| s.chars().next()),
            Some(' ' | '>' | '/' | '\n')
        )
    {
        return Ok(None);
    }
    let bytes = line.as_bytes();
    let mut p = start + 1 + usize::from(closing) + name_end;
    if bytes.get(p) == Some(&b'>') {
        return Ok(Some(p + 1));
    }
    // Reject immediately if no closing `>` exists anywhere in the rest of the line,
    // advancing `next_gt` monotonically so repeated unclosed `<tag` scans stay O(N).
    if *next_gt < p {
        match find_gt_checked(&bytes[p..], parser)? {
            Some(rel) => *next_gt = p + rel,
            None => {
                *no_more_gt = true;
                return Ok(None);
            }
        }
    }
    let mut steps = 0usize;
    loop {
        while let Some(ch) = line.get(p..).and_then(|s| s.chars().next()) {
            if !ch.is_whitespace() {
                break;
            }
            p += ch.len_utf8();
            steps += 1;
            if (steps & 255) == 0 && !parser.can_read() {
                return Err(());
            }
        }
        let Some(ch) = line.get(p..).and_then(|s| s.chars().next()) else {
            return Ok(None);
        };
        if ch == '>' {
            return Ok(Some(p + 1));
        }
        if ch == '/' && bytes.get(p + 1) == Some(&b'>') {
            return Ok(Some(p + 2));
        }
        if !(ch.is_alphabetic() || ch == '_') {
            return Ok(None);
        }
        while let Some(c) = line.get(p..).and_then(|s| s.chars().next()) {
            if !(c.is_alphanumeric() || matches!(c, '-' | ':' | '_' | '.')) {
                break;
            }
            p += c.len_utf8();
            steps += 1;
            crate::step(1);
            if (steps & 255) == 0 && !parser.can_read() {
                return Err(());
            }
        }
        let mut after = p;
        while let Some(c) = line.get(after..).and_then(|s| s.chars().next()) {
            if !c.is_whitespace() {
                break;
            }
            after += c.len_utf8();
        }
        if bytes.get(after) == Some(&b'=') {
            p = after + 1;
            while let Some(c) = line.get(p..).and_then(|s| s.chars().next()) {
                if !c.is_whitespace() {
                    break;
                }
                p += c.len_utf8();
            }
            if let Some(&q @ (b'"' | b'\'')) = bytes.get(p) {
                let no_more_q = if q == b'"' {
                    &mut *no_more_dquote
                } else {
                    &mut *no_more_squote
                };
                if *no_more_q {
                    return Ok(None);
                }
                match find_byte_checked(bytes, p + 1, q, parser)? {
                    Some(close) => p = close + 1,
                    None => {
                        *no_more_q = true;
                        return Ok(None);
                    }
                }
            } else {
                let val_start = p;
                while let Some(c) = line.get(p..).and_then(|s| s.chars().next()) {
                    if c.is_whitespace() || matches!(c, '<' | '>') {
                        break;
                    }
                    p += c.len_utf8();
                    steps += 1;
                    crate::step(1);
                    if (steps & 255) == 0 && !parser.can_read() {
                        return Err(());
                    }
                }
                if p == val_start {
                    return Ok(None);
                }
            }
        }
    }
}

/// Scans `bytes` for the next `>` in bounded chunks, aborting with `Err(())`
/// when `parser.can_read()` expires.
fn find_gt_checked(bytes: &[u8], parser: &mut dyn CellParser) -> Result<Option<usize>, ()> {
    let mut offset = 0usize;
    while offset < bytes.len() {
        if !parser.can_read() {
            return Err(());
        }
        let end = (offset + 256).min(bytes.len());
        if let Some(rel) = bytes[offset..end].iter().position(|&ch| ch == b'>') {
            return Ok(Some(offset + rel));
        }
        offset = end;
    }
    Ok(None)
}

/// Finds the start of a run of exactly `run` backticks at or after `from`,
/// aborting with `Err(())` when `parser.can_read()` expires.
fn closing_backticks(
    bytes: &[u8],
    from: usize,
    run: usize,
    parser: &mut dyn CellParser,
) -> Result<Option<usize>, ()> {
    let mut index = from;
    while index < bytes.len() {
        if !parser.can_read() {
            return Err(());
        }
        let chunk_end = (index + 256).min(bytes.len());
        let Some(rel) = bytes[index..chunk_end].iter().position(|&ch| ch == b'`') else {
            index = chunk_end;
            continue;
        };
        index += rel;
        let mut length = 1;
        while bytes.get(index + length) == Some(&b'`') {
            length += 1;
            if (length & 255) == 0 && !parser.can_read() {
                return Err(());
            }
        }
        if length == run {
            return Ok(Some(index));
        }
        index += length;
    }
    Ok(None)
}

/// Scans `bytes` in 256-byte chunks for `needle`, aborting with `Err(())` when
/// `parser.can_read()` expires.
fn chunked_contains_byte(
    bytes: &[u8],
    needle: u8,
    parser: &mut dyn CellParser,
) -> Result<bool, ()> {
    for chunk in bytes.chunks(256) {
        if !parser.can_read() {
            return Err(());
        }
        if chunk.contains(&needle) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Checks whether `line` contains only ASCII `SPACE` bytes in 256-byte chunks,
/// aborting with `Err(())` when `parser.can_read()` expires.
fn chunked_is_blank(line: &str, parser: &mut dyn CellParser) -> Result<bool, ()> {
    for chunk in line.as_bytes().chunks(256) {
        if !parser.can_read() {
            return Err(());
        }
        if chunk
            .iter()
            .any(|&b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Finds the last `<?` in `line` by scanning backwards in 256-byte chunks,
/// returning the slice after `<?` or aborting with `Err(())` when
/// `parser.can_read()` expires.
fn chunked_rsplit_once_pi<'a>(
    line: &'a str,
    parser: &mut dyn CellParser,
) -> Result<Option<&'a str>, ()> {
    let bytes = line.as_bytes();
    if bytes.len() <= 256 {
        if bytes.len() < 2 {
            return Ok(None);
        }
        if !parser.can_read() {
            return Err(());
        }
        return Ok(line.rsplit_once("<?").map(|(_, tail)| tail));
    }
    let mut hi = bytes.len();
    while hi >= 2 {
        if !parser.can_read() {
            return Err(());
        }
        let lo = hi.saturating_sub(256);
        let chunk_lo = if lo == 0 {
            0
        } else {
            let mut k = lo;
            while k < hi && !line.is_char_boundary(k) {
                k += 1;
            }
            k
        };
        let chunk_hi = if hi == bytes.len() {
            hi
        } else {
            let mut k = hi;
            while k > chunk_lo && !line.is_char_boundary(k) {
                k -= 1;
            }
            k
        };
        if let Some(sub) = line.get(chunk_lo..chunk_hi)
            && let Some(rel) = sub.rfind("<?")
        {
            return Ok(line.get(chunk_lo + rel + 2..));
        }
        hi = if lo == 0 { 0 } else { lo + 1 };
    }
    Ok(None)
}

/// Parses the separator line of a pipe table in a single byte pass.
/// Returns the alignment and the width (dashes and colons) of each column.
pub fn pipe_separator<P: CellParser>(
    line: &str,
    parser: &mut P,
) -> Option<SmallBuf<(Alignment, usize)>> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    // Pre-scan in 256-byte chunks: reject any invalid byte immediately and
    // require both `|` and `-` before allocating any column entries.
    let mut has_pipe = false;
    let mut has_dash = false;
    for chunk in bytes.chunks(256) {
        if !parser.can_read() {
            return None;
        }
        for &b in chunk {
            match b {
                b'|' => has_pipe = true,
                b'-' => has_dash = true,
                b' ' | b'+' | b':' => {}
                _ => return None,
            }
        }
    }
    if !has_pipe || !has_dash {
        return None;
    }
    let mut out = SmallBuf::new((Alignment::AlignDefault, 0));
    has_pipe = false;
    let mut i = 0usize;
    let mut next_check = 256usize;
    // Skip leading spaces, then an optional leading `|` or `+`.
    while i < len && bytes[i] == b' ' {
        i += 1;
        if i >= next_check {
            if !parser.can_read() {
                return None;
            }
            next_check = i + 256;
        }
    }
    if i >= len {
        return None;
    }
    if bytes[i] == b'|' {
        has_pipe = true;
        i += 1;
    } else if bytes[i] == b'+' {
        i += 1;
    }
    loop {
        while i < len && bytes[i] == b' ' {
            i += 1;
            if i >= next_check {
                if !parser.can_read() {
                    return None;
                }
                next_check = i + 256;
            }
        }
        if i >= len {
            break;
        }
        let cell_start = i;
        let left = bytes[i] == b':';
        if left {
            i += 1;
        }
        let dash_start = i;
        while i < len && bytes[i] == b'-' {
            i += 1;
            if i >= next_check {
                if !parser.can_read() {
                    return None;
                }
                next_check = i + 256;
            }
        }
        if i == dash_start {
            return None;
        }
        let right = i < len && bytes[i] == b':';
        if right {
            i += 1;
        }
        let width = i - cell_start;
        while i < len && bytes[i] == b' ' {
            i += 1;
            if i >= next_check {
                if !parser.can_read() {
                    return None;
                }
                next_check = i + 256;
            }
        }
        let align = match (left, right) {
            (true, true) => Alignment::AlignCenter,
            (true, false) => Alignment::AlignLeft,
            (false, true) => Alignment::AlignRight,
            (false, false) => Alignment::AlignDefault,
        };
        out.push((align, width));
        if i >= len {
            break;
        }
        match bytes[i] {
            b'|' => {
                has_pipe = true;
                i += 1;
            }
            b'+' => {
                i += 1;
            }
            _ => return None,
        }
    }
    if !has_pipe || out.as_slice().is_empty() {
        return None;
    }
    Some(out)
}

/// Makes a pipe table row with exactly `count` cells: missing cells are empty and extra cells are dropped.
fn pipe_row<P: CellParser>(
    line: &str,
    cells: &[(usize, usize)],
    count: usize,
    no_backslash: bool,
    parser: &mut P,
) -> Row {
    let mut row_cells = Vec::with_capacity(count);
    for index in 0..count {
        let slice = cells
            .get(index)
            .and_then(|&(s, e)| line.get(s..e))
            .unwrap_or("");
        let trimmed = trim_space(slice);
        let content = if trimmed.is_empty() {
            Vec::new()
        } else {
            vec![Block::Plain(
                parser.plain_trimmed_inlines(trimmed, no_backslash),
            )]
        };
        row_cells.push(Cell {
            attr: Attr::default(),
            align: Alignment::AlignDefault,
            row_span: 1,
            col_span: 1,
            content,
        });
    }
    Row {
        attr: Attr::default(),
        cells: row_cells,
    }
}

/// Parses a pipe table.
pub fn pipe_table<L: AsRef<str>, P: CellParser>(
    lines: &[L],
    options: &TableOptions,
    parser: &mut P,
) -> Option<(Parts, usize)> {
    let header_line = lines.first()?.as_ref();
    if indent(header_line) > 3 {
        return None;
    }
    // The separator check is cheap and fails for most lines, so it comes first.
    let separator_line = lines.get(1)?.as_ref();
    let separator = pipe_separator(separator_line, parser)?;
    let sep = separator.as_slice();
    let raw_html = options.extensions.contains(Extension::RawHtml);
    let tex_math_dollars = options.extensions.contains(Extension::TexMathDollars);
    let count = sep.len();
    let mut cells_buf = SmallBuf::new((0usize, 0usize));
    let header_plain =
        match split_pipes_plain(header_line, raw_html, tex_math_dollars, &mut cells_buf) {
            Some(true) => true,
            Some(false) => return None,
            None => {
                if !split_pipes(header_line, options.extensions, parser, &mut cells_buf) {
                    return None;
                }
                false
            }
        };
    let head = vec![pipe_row(
        header_line,
        cells_buf.as_slice(),
        count,
        header_plain,
        parser,
    )];
    let mut body: Vec<Row> = Vec::with_capacity(lines.len().saturating_sub(2).min(8));
    let mut pos = 2;
    let mut scanned_pi_end = false;
    while let Some(line) = lines.get(pos) {
        if !parser.can_read() {
            return None;
        }
        let line = line.as_ref();
        if is_blank(line) {
            break;
        }
        if let Some(found) = split_pipes_plain(line, raw_html, tex_math_dollars, &mut cells_buf) {
            if !found {
                break;
            }
            body.push(pipe_row(line, cells_buf.as_slice(), count, true, parser));
            pos += 1;
            continue;
        }
        let mut end = pos;
        let mut joined = String::new();
        if raw_html && !scanned_pi_end && (line.len() > 256 || line.as_bytes().contains(&b'<')) {
            let tail = match chunked_rsplit_once_pi(line, parser) {
                Ok(tail) => tail,
                Err(()) => return None,
            };
            if let Some(tail) = tail
                && tail.starts_with(|ch: char| ch.is_ascii_alphabetic())
                && !match chunked_contains_byte(tail.as_bytes(), b'>', parser) {
                    Ok(found) => found,
                    Err(()) => return None,
                }
            {
                for (scanned_lines, next) in lines[pos + 1..].iter().enumerate() {
                    if (scanned_lines & 255) == 0 && !parser.can_read() {
                        return None;
                    }
                    let offset = pos + 1 + scanned_lines;
                    let next = next.as_ref();
                    crate::step(next.len() + 1);
                    match chunked_is_blank(next, parser) {
                        Ok(true) => break,
                        Ok(false) => {}
                        Err(()) => return None,
                    }
                    match chunked_contains_byte(next.as_bytes(), b'>', parser) {
                        Ok(true) => {
                            end = offset;
                            for (join_idx, part) in lines[pos..=end].iter().enumerate() {
                                if (join_idx & 255) == 0 && !parser.can_read() {
                                    return None;
                                }
                                if !joined.is_empty() {
                                    joined.push('\n');
                                }
                                joined.push_str(part.as_ref());
                            }
                            break;
                        }
                        Ok(false) => {}
                        Err(()) => return None,
                    }
                }
                scanned_pi_end = end == pos;
            }
        }
        let row = if joined.is_empty() { line } else { &joined };
        if !split_pipes(row, options.extensions, parser, &mut cells_buf) {
            break;
        }
        body.push(pipe_row(row, cells_buf.as_slice(), count, false, parser));
        pos = end + 1;
    }
    let used = lines.get(..pos).unwrap_or(&[]);
    let wide = used.iter().any(|line| {
        let s = line.as_ref();
        s.len() > options.columns && s.chars().count() > options.columns
    });
    let total: usize = sep.iter().map(|(_, width)| width).sum();
    let col_specs = sep
        .iter()
        .map(|(align, width)| ColSpec {
            align: *align,
            width: if wide && total > 0 {
                ColWidth::ColWidth(*width as f64 / total as f64)
            } else {
                ColWidth::ColWidthDefault
            },
        })
        .collect();
    let parts = Parts {
        col_specs,
        head,
        body,
        foot: Vec::new(),
    };
    Some((parts, pos))
}

impl Parser {
    pub fn table(&mut self, lines: &[Ln], out: &mut Vec<Block>) -> Option<usize> {
        let first = lines.first()?;
        let b0 = first
            .t()
            .as_bytes()
            .get(first.indent())
            .copied()
            .unwrap_or(0);
        let b1 = lines
            .get(1)
            .and_then(|l| l.t().as_bytes().get(l.indent()).copied())
            .unwrap_or(0);
        let is_table_caption_prefix = matches!(b0, b'T' | b't')
            && first
                .t()
                .get(first.indent()..)
                .is_some_and(|s| s.starts_with("Table:") || s.starts_with("table:"));
        if !matches!(b0, b'+' | b'-' | b':')
            && !matches!(b1, b'-' | b'|' | b':' | b'+')
            && !is_table_caption_prefix
        {
            return None;
        }
        let options = TableOptions {
            extensions: self.exts,
            columns: self.columns,
        };
        if matches!(b0, b'*' | b'-' | b'_')
            && is_hrule(first.t())
            && lines.get(1).is_some_and(|l| l.is_blank())
        {
            return None;
        }
        // Direct pipe-table fast path when neither Grid, Multiline, Simple, nor
        // a leading caption can match (b1 is `|`, `:`, or `+`, and b0 cannot start
        // any other table form or caption).
        if self.ext(Extension::PipeTables)
            && matches!(b1, b'|' | b':' | b'+')
            && !matches!(b0, b'+' | b'-' | b':')
            && !is_table_caption_prefix
        {
            let (parts, used) = pipe_table(lines, &options, self)?;
            let mut pos = used + count_blank(rest(lines, used));
            let mut caption_text = None;
            if self.ext(Extension::TableCaptions)
                && let Some((text, cap_used)) = caption_at(rest(lines, pos))
            {
                caption_text = Some(text);
                pos += cap_used;
                pos += count_blank(rest(lines, pos));
            }
            let (attr, caption) = build_caption(caption_text.as_deref(), &options, self);
            let empty_head = parts
                .head
                .iter()
                .all(|row| row.cells.iter().all(|cell| cell.content.is_empty()));
            let head_rows = if empty_head { Vec::new() } else { parts.head };
            let table = Table {
                attr,
                caption,
                col_specs: parts.col_specs,
                head: TableHead {
                    attr: Attr::default(),
                    rows: head_rows,
                },
                bodies: vec![TableBody {
                    attr: Attr::default(),
                    row_head_columns: 0,
                    head: Vec::new(),
                    body: parts.body,
                }],
                foot: TableFoot {
                    attr: Attr::default(),
                    rows: parts.foot,
                },
            };
            out.push(Block::Table(Box::new(table)));
            return Some(pos.max(1));
        }
        let (block, used) = parse_table_with(lines, &options, self, |form, body, opts, p| {
            (p.cold.try_cold_table)(form, body, opts, p)
        })?;
        out.push(block);
        Some(used.max(1))
    }
}

impl CellParser for Parser {
    fn inlines(&mut self, text: &str) -> Vec<Inline> {
        let t = trim_space(text);
        if t.is_empty() {
            Vec::new()
        } else if ends_with_escape(t) {
            // The text ends without a line break, so its final backslash
            // is text and not an escaped line break.
            vec![self.placeholder(&format!("{t}\\"))]
        } else {
            self.inline_or_placeholder(t)
        }
    }

    fn plain_trimmed_inlines(&mut self, trimmed: &str, no_backslash: bool) -> Vec<Inline> {
        if trimmed.is_empty() {
            Vec::new()
        } else if !no_backslash && ends_with_escape(trimmed) {
            vec![self.placeholder(&format!("{trimmed}\\"))]
        } else if self.depth + 8 < self.max_depth && !self.ext(Extension::RebaseRelativePaths) {
            if let Some(fast) = self.try_parse_plain_trimmed(trimmed, trimmed.len()) {
                return fast;
            }
            if !trimmed
                .as_bytes()
                .iter()
                .any(|&b| matches!(b, b'[' | b'@' | b'\\' | b'$' | b'<' | b'^' | b'{'))
            {
                return self.parse_inlines_skip_plain(trimmed);
            }
            vec![self.placeholder_non_plain(trimmed)]
        } else {
            vec![self.placeholder(trimmed)]
        }
    }

    fn blocks(&mut self, text: &str) -> Vec<Block> {
        let mut lines: Vec<Ln> = text.split('\n').map(|t| Ln::new(t, 0)).collect();
        lines.push(Ln::new("", 0));
        Parser::blocks(self, &lines).unwrap_or_default()
    }

    fn attributes(&mut self, text: &str) -> Option<Attr> {
        self.parse_attr(text.trim_matches(SPACE))
    }

    fn can_read(&mut self) -> bool {
        Parser::can_read(self)
    }

    fn max_table_cells(&self) -> usize {
        self.max_table_cells
    }

    fn fail(&mut self, message: String) {
        Parser::fail(self, weavon_core::Error::App(message.into()));
    }

    fn mark_phase2(&mut self) {
        self.phase2_extra += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct CountingParser {
        can_read_calls: usize,
    }

    impl CellParser for CountingParser {
        fn inlines(&mut self, _text: &str) -> Vec<Inline> {
            Vec::new()
        }

        fn blocks(&mut self, _text: &str) -> Vec<Block> {
            Vec::new()
        }

        fn attributes(&mut self, _text: &str) -> Option<Attr> {
            None
        }

        fn can_read(&mut self) -> bool {
            self.can_read_calls += 1;
            true
        }
    }

    #[test]
    fn pipe_separator_rejects_invalid_byte_on_first_chunk() {
        let mut line = String::with_capacity(1024 * 1024 + 2);
        line.push_str("+x");
        line.extend(std::iter::repeat_n('-', 1024 * 1024));
        let mut parser = CountingParser { can_read_calls: 0 };
        assert!(pipe_separator(&line, &mut parser).is_none());
        assert_eq!(parser.can_read_calls, 1);
    }

    #[test]
    fn pipe_separator_requires_pipe_and_dash_and_parses_valid_line() {
        let mut parser = CountingParser { can_read_calls: 0 };
        assert!(pipe_separator("|   |   |", &mut parser).is_none());
        assert!(pipe_separator("---+---", &mut parser).is_none());
        let cols = pipe_separator("|:---|:---:|---:|", &mut parser).expect("valid pipe separator");
        assert_eq!(
            cols.as_slice(),
            &[
                (Alignment::AlignLeft, 4),
                (Alignment::AlignCenter, 5),
                (Alignment::AlignRight, 4),
            ]
        );
    }
}
