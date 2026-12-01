//! The table parser of the Markdown reader: simple, multiline, grid and pipe tables.

mod dashed;
mod grid;
#[cfg(test)]
mod tests;

use dashed::{char_width, inline_cell, multiline_table, simple_table};
use grid::grid_table;

use crate::block::{Ln, Parser, SPACE, ends_with_escape, is_hrule};
use std::collections::BTreeSet;
use weavon_core::{Extension, Extensions};

use weavon_ast::{
    Alignment, Attr, Block, Caption, Cell, ColSpec, ColWidth, Inline, Row, Table, TableBody,
    TableFoot, TableHead,
};

/// The callbacks that the main parser gives to the table parser.
pub(crate) trait CellParser {
    /// Parses the inline content of a cell or a caption. The text is raw Markdown and can contain newlines.
    fn inlines(&mut self, text: &str) -> Vec<Inline>;
    /// Parses the block content of a grid table cell. The text is raw Markdown with the cell indentation removed.
    fn blocks(&mut self, text: &str) -> Vec<Block>;
    /// Parses an attribute text such as `{#id .class key=value}` (with the braces). Returns None when the text is not valid attributes.
    fn attributes(&mut self, text: &str) -> Option<Attr>;
}

pub(crate) struct TableOptions {
    pub extensions: Extensions,
    pub columns: usize,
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

/// Tries to parse a table at the start of `lines`.
/// `lines` are the remaining lines of the current block container, which the parse reads in place. Each line has no newline at the end; tabs are already expanded to spaces.
/// A caption line before the table (`Table: ...` or `: ...`) is part of the table.
/// Returns the table block and the number of lines that it uses (including the caption and the blank line after a caption or a table when Pandoc uses it), or None when no table starts here.
pub(crate) fn parse_table<L: AsRef<str>>(
    lines: &[L],
    options: &TableOptions,
    parser: &mut dyn CellParser,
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
    let (form, (parts, used)) = forms.find_map(|form| {
        let found = match form {
            TableForm::Grid => grid_table(body, options, parser),
            TableForm::MultilineHeader => multiline_table(body, options, parser, false),
            TableForm::Simple => simple_table(body, parser),
            TableForm::MultilineHeadless => multiline_table(body, options, parser, true),
            TableForm::Pipe => pipe_table(body, options, parser),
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
        attr.attributes.push((GRID_MARK.into(), String::new()));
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
struct Parts {
    /// One specification for each column.
    col_specs: Vec<ColSpec>,
    /// The head rows.
    head: Vec<Row>,
    /// The body rows.
    body: Vec<Row>,
    /// The foot rows.
    foot: Vec<Row>,
}

/// The hidden attribute of a grid table. A cell of a grid table holds blocks,
/// so an image alone in it is a figure; the resolve step removes the mark.
pub(crate) const GRID_MARK: &str = "\u{0}grid";

fn table_candidate<L: AsRef<str>>(lines: &[L]) -> Option<&[L]> {
    let is_dashes = |line: &L| {
        let text = line.as_ref().trim_matches(SPACE);
        !text.is_empty() && text.chars().all(|c| matches!(c, '-' | ' ' | ':'))
    };
    let first = lines.first()?;
    let text = first.as_ref();
    let trimmed = text.trim_start_matches(SPACE);
    let dash_start = is_dashes(first);
    let caption_first = caption_prefix(trimmed).is_some();
    if !(dash_start
        || text.contains('|')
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
fn rest<L>(lines: &[L], start: usize) -> &[L] {
    lines.get(start..).unwrap_or(&[])
}

/// Returns true when the line has only spaces.
fn is_blank(line: &str) -> bool {
    line.trim_matches(SPACE).is_empty()
}

/// Counts the blank lines at the start of `lines`.
fn count_blank<L: AsRef<str>>(lines: &[L]) -> usize {
    lines
        .iter()
        .take_while(|line| is_blank(line.as_ref()))
        .count()
}

/// Counts the leading spaces of a line.
fn indent(line: &str) -> usize {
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

/// Splits a pipe table row at the pipes that are not escaped and not in a code span.
/// Returns None when the line has no such pipe.
fn split_pipes(line: &str, raw_html: bool) -> Option<Vec<String>> {
    let chars: Vec<char> = line.chars().collect();
    let mut cells = vec![String::new()];
    let mut pipes = 0;
    let mut index = 0;
    while let Some(&c) = chars.get(index) {
        let mut take = 1;
        if c == '\\' {
            take = if chars.get(index + 1).is_some() { 2 } else { 1 };
        } else if c == '`' {
            let run = chars.iter().skip(index).take_while(|c| **c == '`').count();
            take = run;
            if let Some(close) = closing_backticks(&chars, index + run, run) {
                take = close + run - index;
            }
        } else if c == '<'
            && raw_html
            && chars.get(index + 1) == Some(&'?')
            && chars.get(index + 2).is_some_and(char::is_ascii_alphabetic)
            && let Some(end) = chars[index + 3..].iter().position(|&ch| ch == '>')
        {
            take = 4 + end;
        } else if c == '|' {
            pipes += 1;
            cells.push(String::new());
            index += 1;
            continue;
        }
        if let Some(cell) = cells.last_mut() {
            cell.extend(chars.iter().skip(index).take(take));
        }
        index += take;
    }
    if pipes == 0 {
        return None;
    }
    if cells.first().is_some_and(|cell| is_blank(cell)) {
        cells.remove(0);
    }
    if cells.last().is_some_and(|cell| is_blank(cell)) {
        cells.pop();
    }
    Some(cells)
}

/// Finds the start of a run of exactly `run` backticks at or after `from`.
fn closing_backticks(chars: &[char], from: usize, run: usize) -> Option<usize> {
    let mut index = from;
    while index < chars.len() {
        let length = chars.iter().skip(index).take_while(|c| **c == '`').count();
        if length == run {
            return Some(index);
        }
        index += length.max(1);
    }
    None
}

/// Parses the separator line of a pipe table. Returns the alignment and the width (dashes and colons) of each column.
fn pipe_separator(line: &str) -> Option<Vec<(Alignment, usize)>> {
    if !line.contains('|') || !line.contains('-') {
        return None;
    }
    if !line
        .chars()
        .all(|c| matches!(c, ' ' | '|' | '+' | ':' | '-'))
    {
        return None;
    }
    let mut parts: Vec<&str> = line.split(['|', '+']).collect();
    if parts.first().is_some_and(|part| is_blank(part)) {
        parts.remove(0);
    }
    if parts.last().is_some_and(|part| is_blank(part)) {
        parts.pop();
    }
    parts
        .iter()
        .map(|part| {
            let part = part.trim_matches(SPACE);
            let left = part.starts_with(':');
            let right = part.ends_with(':') && part.len() > 1;
            let dashes = part.trim_matches(':');
            if dashes.is_empty() || !dashes.chars().all(|c| c == '-') {
                return None;
            }
            let align = match (left, right) {
                (true, true) => Alignment::AlignCenter,
                (true, false) => Alignment::AlignLeft,
                (false, true) => Alignment::AlignRight,
                (false, false) => Alignment::AlignDefault,
            };
            Some((align, part.chars().count()))
        })
        .collect()
}

/// Makes a pipe table row with exactly `count` cells: missing cells are empty and extra cells are dropped.
fn pipe_row(cells: &[String], count: usize, parser: &mut dyn CellParser) -> Row {
    let cells = (0..count)
        .map(|index| inline_cell(cells.get(index).map_or("", String::as_str), parser))
        .collect();
    Row {
        attr: Attr::default(),
        cells,
    }
}

/// Parses a pipe table.
fn pipe_table<L: AsRef<str>>(
    lines: &[L],
    options: &TableOptions,
    parser: &mut dyn CellParser,
) -> Option<(Parts, usize)> {
    let header_line = lines.first()?.as_ref();
    if indent(header_line) > 3 {
        return None;
    }
    let header = split_pipes(header_line, options.extensions.contains(Extension::RawHtml))?;
    let separator_line = lines.get(1)?.as_ref();
    let separator = pipe_separator(separator_line)?;
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut pos = 2;
    let mut scanned_pi_end = false;
    while let Some(line) = lines.get(pos) {
        let line = line.as_ref();
        if is_blank(line) {
            break;
        }
        let mut end = pos;
        let mut joined = String::new();
        if options.extensions.contains(Extension::RawHtml)
            && !scanned_pi_end
            && let Some((_, tail)) = line.rsplit_once("<?")
            && tail.starts_with(|ch: char| ch.is_ascii_alphabetic())
            && !tail.contains('>')
        {
            for (offset, next) in lines.iter().enumerate().skip(pos + 1) {
                let next = next.as_ref();
                crate::step(next.len() + 1);
                if is_blank(next) {
                    break;
                }
                if next.contains('>') {
                    end = offset;
                    for part in &lines[pos..=end] {
                        if !joined.is_empty() {
                            joined.push('\n');
                        }
                        joined.push_str(part.as_ref());
                    }
                    break;
                }
            }
            scanned_pi_end = end == pos;
        }
        let row = if joined.is_empty() { line } else { &joined };
        let Some(cells) = split_pipes(row, options.extensions.contains(Extension::RawHtml)) else {
            break;
        };
        rows.push(cells);
        pos = end + 1;
    }
    let used = lines.get(..pos).unwrap_or(&[]);
    let wide = used
        .iter()
        .any(|line| line.as_ref().chars().count() > options.columns);
    let total: usize = separator.iter().map(|(_, width)| width).sum();
    let col_specs = separator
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
    let count = separator.len();
    let head = vec![pipe_row(&header, count, parser)];
    let body = rows
        .iter()
        .map(|cells| pipe_row(cells, count, parser))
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
    pub(crate) fn table(&mut self, lines: &[Ln], out: &mut Vec<Block>) -> Option<usize> {
        let options = TableOptions {
            extensions: self.exts,
            columns: self.columns,
        };
        if lines.first().is_some_and(|l| is_hrule(l.t()))
            && lines.get(1).is_some_and(|l| l.is_blank())
        {
            return None;
        }
        let (block, used) = parse_table(lines, &options, self)?;
        out.push(block);
        Some(used.max(1))
    }
}

impl CellParser for Parser {
    fn inlines(&mut self, text: &str) -> Vec<Inline> {
        let t = text.trim_matches(SPACE);
        if t.is_empty() {
            Vec::new()
        } else if ends_with_escape(t) {
            // The text ends without a line break, so its final backslash
            // is text and not an escaped line break.
            vec![self.placeholder(&format!("{t}\\"))]
        } else {
            vec![self.placeholder(t)]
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
}
