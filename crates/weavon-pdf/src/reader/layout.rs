//! The recovery of blocks from untagged pages.
//!
//! The reader sorts the text runs into lines, top to bottom and then left
//! to right. It then reads blocks from the lines: tables from lines with
//! aligned column gaps, code blocks from monospace lines, headings from
//! short lines with a larger font, lists from lines that start with a
//! bullet or a number, and paragraphs from the other lines. A larger
//! vertical gap starts a new paragraph.
//!
//! Each pass is linear in the number of lines, after one sort of the runs.
//! A table scan that the cell budget refuses marks its lines, so no later
//! scan reads them again.

use weavon_ast::{
    Attr, Block, Caption, Cell, ColSpec, Inline, ListAttributes, ListNumberDelim, ListNumberStyle,
    Row, Table, TableBody, TableFoot, TableHead,
};
use weavon_core::{Context, Result};

use super::content::{PageContent, TextRun};
use super::tags::tighten;
use super::text::{Ignore, assemble};

/// The characters that start a bullet list item.
const BULLETS: &[char] = &[
    '\u{2022}', '\u{25E6}', '\u{25AA}', '\u{2023}', '\u{25CF}', '\u{25CB}', '\u{25A0}', '\u{2013}',
    '\u{2043}', '\u{00B7}', '-', '*',
];

/// Returns `true` for a bullet character.
pub(crate) fn is_bullet(c: char) -> bool {
    BULLETS.contains(&c)
}

/// The minimum gap between two table columns, in font sizes.
const COLUMN_GAP: f64 = 1.8;

/// Returns the median font size of the text that is not an artifact,
/// weighted by the number of characters.
pub(crate) fn body_size(contents: &[PageContent]) -> f64 {
    let mut sizes: Vec<(f64, usize)> = contents
        .iter()
        .flat_map(|content| &content.runs)
        .filter(|run| !run.is_artifact && run.font_size.is_finite() && run.font_size > 0.0)
        .map(|run| {
            (
                run.font_size,
                run.text.chars().filter(|c| !c.is_whitespace()).count(),
            )
        })
        .filter(|(_, count)| *count > 0)
        .collect();
    if sizes.is_empty() {
        return 10.0;
    }
    sizes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: usize = sizes.iter().map(|(_, count)| count).sum();
    let mut seen = 0;
    for (size, count) in &sizes {
        seen += count;
        if seen * 2 >= total {
            return *size;
        }
    }
    sizes[sizes.len() - 1].0
}

/// One line of text.
struct Line<'r> {
    runs: Vec<&'r TextRun>,
    y: f64,
    x0: f64,
    size: f64,
    /// The column spans: each is a range of `runs`.
    spans: Vec<std::ops::Range<usize>>,
}

impl Line<'_> {
    fn text(&self) -> String {
        self.runs
            .iter()
            .map(|run| run.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn bold(&self) -> bool {
        self.runs
            .iter()
            .all(|run| run.bold || run.text.trim().is_empty())
    }

    fn monospace(&self) -> bool {
        self.runs
            .iter()
            .all(|run| run.monospace || run.text.trim().is_empty())
    }

    fn span_start(&self, index: usize) -> f64 {
        self.runs[self.spans[index].start].x
    }

    fn span_end(&self, index: usize) -> f64 {
        self.runs[self.spans[index].end - 1].end_x
    }
}

fn lines_of(runs: &[TextRun]) -> Vec<Line<'_>> {
    let mut sorted: Vec<&TextRun> = runs
        .iter()
        .filter(|run| !run.is_artifact && !run.text.trim().is_empty())
        .collect();
    sorted.sort_by(|a, b| b.y.total_cmp(&a.y).then(a.x.total_cmp(&b.x)));
    let mut lines: Vec<Line<'_>> = Vec::new();
    for run in sorted {
        match lines.last_mut() {
            Some(line) if (line.y - run.y).abs() <= 0.4 * line.size.max(run.font_size).max(0.1) => {
                line.runs.push(run);
                line.size = line.size.max(run.font_size);
            }
            _ => lines.push(Line {
                runs: vec![run],
                y: run.y,
                x0: run.x,
                size: run.font_size,
                spans: Vec::new(),
            }),
        }
    }
    for line in &mut lines {
        line.runs.sort_by(|a, b| a.x.total_cmp(&b.x));
        line.x0 = line.runs[0].x;
        let mut start = 0;
        for index in 1..line.runs.len() {
            let gap = line.runs[index].x - line.runs[index - 1].end_x;
            if gap >= COLUMN_GAP * line.size {
                line.spans.push(start..index);
                start = index;
            }
        }
        line.spans.push(start..line.runs.len());
    }
    lines
}

/// What starts a list item.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Marker {
    Bullet,
    Number(i64, ListNumberDelim),
}

fn marker(text: &str) -> Option<Marker> {
    let text = text.trim_start();
    let mut chars = text.chars();
    let first = chars.next()?;
    if is_bullet(first) {
        return match chars.next() {
            None => Some(Marker::Bullet),
            Some(c) if c.is_whitespace() => Some(Marker::Bullet),
            _ => None,
        };
    }
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || digits.len() > 3 {
        return None;
    }
    let mut rest = text[digits.len()..].chars();
    let delim = match rest.next()? {
        '.' => ListNumberDelim::Period,
        ')' => ListNumberDelim::OneParen,
        _ => return None,
    };
    match rest.next() {
        None => {}
        Some(c) if c.is_whitespace() => {}
        _ => return None,
    }
    Some(Marker::Number(digits.parse().ok()?, delim))
}

/// Removes the list marker from the start of inlines.
fn strip_marker(inlines: &mut Vec<Inline>) {
    let Some(Inline::Str(first)) = inlines.first_mut() else {
        return;
    };
    let cut = if first.starts_with(is_bullet) {
        first.chars().next().map_or(0, char::len_utf8)
    } else {
        let digits = first.chars().take_while(char::is_ascii_digit).count();
        match first[digits..].chars().next() {
            Some('.' | ')') => digits + 1,
            _ => 0,
        }
    };
    first.drain(..cut);
    if first.is_empty() {
        inlines.remove(0);
        if matches!(inlines.first(), Some(Inline::Space)) {
            inlines.remove(0);
        }
    }
}

struct Reader<'l, 'r> {
    lines: &'l [Line<'r>],
    body: f64,
    /// The largest baseline distance between two lines of a paragraph.
    paragraph_gap: f64,
    cells_left: &'l mut usize,
    /// The lines before this index start no table: a scan that the cell
    /// budget refused read them.
    no_table_until: usize,
    context: &'l Context,
}

/// The result of a table scan.
enum Scan {
    /// A table and its number of lines.
    Table(Block, usize),
    /// No table starts at the line.
    None,
    /// The lines from the start to this index have aligned columns, but
    /// the table needs more cells than the budget has.
    Refused(usize),
}

/// Returns the blocks of one untagged page. `body` is the body font size
/// of the document. The error is the deadline.
pub(crate) fn page_blocks(
    runs: &[TextRun],
    body: f64,
    cells_left: &mut usize,
    context: &Context,
) -> Result<Vec<Block>> {
    context.check_deadline()?;
    let lines = lines_of(runs);
    let mut deltas: Vec<f64> = lines
        .windows(2)
        .map(|pair| pair[0].y - pair[1].y)
        .filter(|delta| *delta > 0.0 && *delta < 3.0 * body)
        .collect();
    deltas.sort_by(f64::total_cmp);
    let median = deltas.get(deltas.len() / 2).copied();
    let paragraph_gap = match median {
        Some(median) => (1.3 * median).min(1.55 * body).max(1.1 * body),
        None => 1.55 * body,
    };
    let mut reader = Reader {
        lines: &lines,
        body,
        paragraph_gap,
        cells_left,
        no_table_until: 0,
        context,
    };
    reader.blocks()
}

impl Reader<'_, '_> {
    /// Returns `true` when `next` follows `line` with paragraph spacing.
    fn close(&self, line: &Line<'_>, next: &Line<'_>) -> bool {
        let delta = line.y - next.y;
        let scale = line.size.max(next.size) / self.body.max(0.1);
        delta > 0.0 && delta <= self.paragraph_gap * scale.max(1.0)
    }

    fn heading_level(&self, line: &Line<'_>) -> Option<i64> {
        let text = line.text();
        if text.chars().count() > 200 || marker(&text).is_some() {
            return None;
        }
        let ratio = line.size / self.body.max(0.1);
        if ratio >= 1.6 {
            Some(1)
        } else if ratio >= 1.35 {
            Some(2)
        } else if ratio >= 1.18 || (ratio >= 1.05 && line.bold()) {
            Some(3)
        } else {
            None
        }
    }

    fn blocks(&mut self) -> Result<Vec<Block>> {
        let mut out = Vec::new();
        let mut index = 0;
        let mut steps = 0usize;
        while index < self.lines.len() {
            steps += 1;
            if steps.is_multiple_of(1024) {
                self.context.check_deadline()?;
            }
            if index >= self.no_table_until {
                match self.table(index) {
                    Scan::Table(block, count) => {
                        out.push(block);
                        index += count;
                        continue;
                    }
                    Scan::Refused(end) => self.no_table_until = end,
                    Scan::None => {}
                }
            }
            let line = &self.lines[index];
            let count = if line.monospace() {
                self.code(index, &mut out)
            } else if let Some(level) = self.heading_level(line) {
                self.heading(index, level, &mut out)
            } else if let Some(marker) = marker(&line.text()) {
                self.list(index, marker, &mut out)
            } else {
                self.paragraph(index, &mut out)
            };
            index += count.max(1);
        }
        Ok(out)
    }

    fn runs(&self, lines: std::ops::Range<usize>) -> Vec<&TextRun> {
        self.lines[lines]
            .iter()
            .flat_map(|line| line.runs.iter().copied())
            .collect()
    }

    fn code(&self, start: usize, out: &mut Vec<Block>) -> usize {
        let mut end = start + 1;
        while end < self.lines.len()
            && self.lines[end].monospace()
            && self.lines[end - 1].y - self.lines[end].y < 3.0 * self.lines[end].size
        {
            end += 1;
        }
        let x0 = self.lines[start..end]
            .iter()
            .map(|line| line.x0)
            .fold(f64::INFINITY, f64::min);
        let mut text = String::new();
        for (offset, line) in self.lines[start..end].iter().enumerate() {
            if offset > 0 {
                text.push('\n');
            }
            let first = line.runs[0];
            let chars = first.text.chars().count().max(1) as f64;
            let advance = ((first.end_x - first.x) / chars).max(0.1);
            let indent = ((line.x0 - x0) / advance).round().clamp(0.0, 200.0) as usize;
            text.extend(std::iter::repeat_n(' ', indent));
            let mut previous: Option<&TextRun> = None;
            for run in &line.runs {
                if let Some(previous) = previous {
                    let gap = ((run.x - previous.end_x) / advance)
                        .round()
                        .clamp(0.0, 200.0);
                    text.extend(std::iter::repeat_n(' ', gap as usize));
                }
                text.push_str(&run.text);
                previous = Some(run);
            }
        }
        out.push(Block::code_block(Attr::default(), text.into()));
        end - start
    }

    fn heading(&self, start: usize, level: i64, out: &mut Vec<Block>) -> usize {
        let mut end = start + 1;
        while end < self.lines.len()
            && end - start < 3
            && self.heading_level(&self.lines[end]) == Some(level)
            && (self.lines[end].size - self.lines[start].size).abs() < 0.05 * self.lines[start].size
            && self.close(&self.lines[end - 1], &self.lines[end])
        {
            end += 1;
        }
        let runs = self.runs(start..end);
        let inlines = assemble(&runs, Ignore::uniform(&runs));
        if !inlines.is_empty() {
            out.push(Block::header(level, Attr::default(), inlines));
        }
        end - start
    }

    fn list(&self, start: usize, first: Marker, out: &mut Vec<Block>) -> usize {
        let ordered = matches!(first, Marker::Number(..));
        let mut items: Vec<std::ops::Range<usize>> = Vec::new();
        let mut index = start;
        while index < self.lines.len() {
            let line = &self.lines[index];
            let Some(kind) = marker(&line.text()) else {
                break;
            };
            if matches!(kind, Marker::Number(..)) != ordered {
                break;
            }
            if index > start && !self.close_item(&self.lines[index - 1], line) {
                break;
            }
            let mut end = index + 1;
            while end < self.lines.len() {
                let next = &self.lines[end];
                if marker(&next.text()).is_some()
                    || next.x0 <= line.x0 + 0.3 * line.size
                    || !self.close(&self.lines[end - 1], next)
                    || self.heading_level(next).is_some()
                {
                    break;
                }
                end += 1;
            }
            items.push(index..end);
            index = end;
        }
        let mut bodies: Vec<Vec<Block>> = items
            .iter()
            .map(|range| {
                let mut inlines = assemble(&self.runs(range.clone()), Ignore::default());
                strip_marker(&mut inlines);
                vec![Block::Para(inlines)]
            })
            .collect();
        tighten(&mut bodies);
        out.push(match first {
            Marker::Number(start_number, delim) => Block::ordered_list(
                ListAttributes {
                    start: start_number,
                    style: ListNumberStyle::Decimal,
                    delim,
                },
                bodies,
            ),
            Marker::Bullet => Block::BulletList(bodies),
        });
        index - start
    }

    /// Returns `true` when a list item follows the line before with list
    /// spacing: at most two paragraph gaps.
    fn close_item(&self, line: &Line<'_>, next: &Line<'_>) -> bool {
        let delta = line.y - next.y;
        delta > 0.0 && delta <= 2.0 * self.paragraph_gap
    }

    fn paragraph(&self, start: usize, out: &mut Vec<Block>) -> usize {
        let mut end = start + 1;
        while end < self.lines.len() {
            let next = &self.lines[end];
            let previous = &self.lines[end - 1];
            let ratio = next.size / previous.size.max(0.1);
            if !self.close(previous, next)
                || !(0.85..=1.15).contains(&ratio)
                || next.monospace()
                || self.heading_level(next).is_some()
                || marker(&next.text()).is_some()
                || next.spans.len() > 1
            {
                break;
            }
            end += 1;
        }
        let inlines = assemble(&self.runs(start..end), Ignore::default());
        if !inlines.is_empty() {
            out.push(Block::Para(inlines));
        }
        end - start
    }

    /// Returns a table that starts at line `start`, and the number of
    /// lines, when two or more lines have the same aligned columns. A
    /// table that needs more cells than the budget has gives the end of
    /// its lines, so the caller does not scan them again.
    fn table(&mut self, start: usize) -> Scan {
        let first = &self.lines[start];
        let columns = first.spans.len();
        if columns < 2 {
            return Scan::None;
        }
        let mut end = start + 1;
        while end < self.lines.len() {
            let line = &self.lines[end];
            let previous = &self.lines[end - 1];
            if line.spans.len() != columns
                || previous.y - line.y > 2.5 * line.size.max(previous.size)
                || !(0..columns).all(|column| {
                    let start_near = (line.span_start(column) - first.span_start(column)).abs()
                        <= 2.0 * line.size;
                    let overlaps = line.span_start(column) < first.span_end(column)
                        && line.span_end(column) > first.span_start(column);
                    start_near || overlaps
                })
            {
                break;
            }
            end += 1;
        }
        let count = end - start;
        if count < 2 {
            return Scan::None;
        }
        if count * columns > *self.cells_left {
            return Scan::Refused(end);
        }
        *self.cells_left -= count * columns;
        let header = self.lines[start].bold() && !self.lines[start + 1..end].iter().all(Line::bold);
        let row = |line: &Line<'_>, header: bool| Row {
            attr: Attr::default(),
            cells: line
                .spans
                .iter()
                .map(|span| {
                    let runs = &line.runs[span.clone()];
                    let ignore = if header {
                        Ignore::uniform(runs)
                    } else {
                        Ignore::default()
                    };
                    let inlines = assemble(runs, ignore);
                    Cell {
                        content: if inlines.is_empty() {
                            Vec::new()
                        } else {
                            vec![Block::Plain(inlines)]
                        },
                        ..Cell::default()
                    }
                })
                .collect(),
        };
        let mut rows = self.lines[start..end].iter();
        let head = if header {
            rows.next()
                .map(|line| vec![row(line, true)])
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let body: Vec<Row> = rows.map(|line| row(line, false)).collect();
        let table = Table {
            attr: Attr::default(),
            caption: Caption::default(),
            col_specs: vec![ColSpec::default(); columns],
            head: TableHead {
                attr: Attr::default(),
                rows: head,
            },
            bodies: vec![TableBody {
                body,
                ..TableBody::default()
            }],
            foot: TableFoot::default(),
        };
        Scan::Table(Block::Table(Box::new(table)), count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_need_a_space_or_their_own_run() {
        assert_eq!(marker("\u{2022} item"), Some(Marker::Bullet));
        assert_eq!(marker("\u{2022}"), Some(Marker::Bullet));
        assert_eq!(
            marker("12. item"),
            Some(Marker::Number(12, ListNumberDelim::Period))
        );
        assert_eq!(
            marker("3) item"),
            Some(Marker::Number(3, ListNumberDelim::OneParen))
        );
        assert_eq!(marker("-5 degrees"), None);
        assert_eq!(marker("1.5 litres"), None);
        assert_eq!(marker("Plain text"), None);
    }
}
