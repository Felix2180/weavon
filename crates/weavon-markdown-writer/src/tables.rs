//! Tables: simple, pipe, multiline and grid tables, and the HTML form.

mod grid;

use grid::grid_span_lines;
use weavon_ast::SortCold as _;

use weavon_ast::{Alignment, Attr, Block, Cell, ColWidth, Inline, Row, Table, Text};
use weavon_core::{Extension, LogMessage, Result};
use weavon_layout::{
    Doc, blankline, cblock, chomp, cr, empty, lblock, literal, nest, nowrap, rblock, real_length,
    vfill,
};

use crate::W;

/// The cells of a table in a plain grid: one header row and the body rows.
struct Grid<'t> {
    aligns: Vec<Alignment>,
    widths: Vec<f64>,
    head: Option<Vec<&'t Cell>>,
    body: Vec<Vec<&'t Cell>>,
    /// The index in `body` of the first row of the table foot.
    foot_start: Option<usize>,
    has_spans: bool,
}

fn grid(table: &Table) -> Grid<'_> {
    let aligns = table.col_specs.iter().map(|spec| spec.align).collect();
    let widths = table
        .col_specs
        .iter()
        .map(|spec| match spec.width {
            ColWidth::ColWidth(w) => w,
            ColWidth::ColWidthDefault => 0.0,
        })
        .collect();
    let all_rows = table
        .head
        .rows
        .iter()
        .chain(
            table
                .bodies
                .iter()
                .flat_map(|b| b.head.iter().chain(b.body.iter())),
        )
        .chain(table.foot.rows.iter());
    let has_spans = all_rows
        .flat_map(|row| row.cells.iter())
        .any(|cell| cell.row_span != 1 || cell.col_span != 1);
    let mut head_rows: Vec<Vec<&Cell>> = table
        .head
        .rows
        .iter()
        .map(|r| r.cells.iter().collect())
        .collect();
    let mut body: Vec<Vec<&Cell>> = Vec::new();
    for section in &table.bodies {
        for row in section.head.iter().chain(section.body.iter()) {
            body.push(row.cells.iter().collect());
        }
    }
    let foot_start = (!table.foot.rows.is_empty()).then_some(body.len());
    for row in &table.foot.rows {
        body.push(row.cells.iter().collect());
    }
    let head = if head_rows.is_empty() {
        None
    } else {
        Some(head_rows.remove(0))
    };
    Grid {
        aligns,
        widths,
        head,
        body,
        foot_start,
        has_spans,
    }
}

/// A cell at its first row and column of the table grid.
struct Placed<'t> {
    cell: &'t Cell,
    row: usize,
    col: usize,
    cols: usize,
}

/// A table on its grid of rows and columns, for the forms that show spans.
struct Layout<'t> {
    cells: Vec<Placed<'t>>,
    /// The index in `cells` of the cell that covers each row and column.
    owner: Vec<Vec<Option<usize>>>,
    head_rows: usize,
    /// The first row of the table foot.
    foot_start: Option<usize>,
}

/// Places each cell at the first free column of its row. A span stops at
/// the end of its table section and at a column that a cell above covers.
fn layout(table: &Table, columns: usize) -> Layout<'_> {
    let mut sections: Vec<Vec<&Row>> = vec![table.head.rows.iter().collect()];
    for body in &table.bodies {
        sections.push(body.head.iter().chain(body.body.iter()).collect());
    }
    sections.push(table.foot.rows.iter().collect());
    let foot_rows = table.foot.rows.len();
    let mut out = Layout {
        cells: Vec::new(),
        owner: Vec::new(),
        head_rows: table.head.rows.len(),
        foot_start: None,
    };
    for rows in &sections {
        let start = out.owner.len();
        out.owner.extend(rows.iter().map(|_| vec![None; columns]));
        for (offset, row) in rows.iter().enumerate() {
            let r = start + offset;
            let mut c = 0;
            for cell in &row.cells {
                while out.owner[r].get(c).is_some_and(Option::is_some) {
                    c += 1;
                }
                if c >= columns {
                    break;
                }
                let wanted = usize::try_from(cell.col_span).unwrap_or(1).max(1);
                let cols = out.owner[r][c..]
                    .iter()
                    .take(wanted)
                    .take_while(|o| o.is_none())
                    .count();
                let span_rows = usize::try_from(cell.row_span).unwrap_or(1).max(1);
                let span_rows = span_rows.min(rows.len() - offset);
                let index = out.cells.len();
                for line in &mut out.owner[r..r + span_rows] {
                    for slot in &mut line[c..c + cols] {
                        slot.get_or_insert(index);
                    }
                }
                out.cells.push(Placed {
                    cell,
                    row: r,
                    col: c,
                    cols,
                });
                c += cols;
            }
        }
    }
    if foot_rows > 0 {
        out.foot_start = Some(out.owner.len() - foot_rows);
    }
    out
}

impl<'t> Layout<'t> {
    /// The cell that starts at a position, else `blank`: the first row is
    /// the header and the other rows are the body.
    fn positions<'a>(&self, g: &Grid<'a>, blank: &'a Cell) -> Grid<'a>
    where
        't: 'a,
    {
        let rows: Vec<Vec<&'a Cell>> = self
            .owner
            .iter()
            .enumerate()
            .map(|(r, line)| {
                line.iter()
                    .enumerate()
                    .map(|(c, slot)| match slot.map(|i| &self.cells[i]) {
                        Some(p) if p.row == r && p.col == c => p.cell,
                        _ => blank,
                    })
                    .collect()
            })
            .collect();
        let mut rows = rows.into_iter();
        let head = if self.head_rows > 0 {
            rows.next()
        } else {
            None
        };
        Grid {
            aligns: g.aligns.clone(),
            widths: g.widths.clone(),
            head,
            body: rows.collect(),
            foot_start: self.foot_start.map(|f| f - usize::from(self.head_rows > 0)),
            has_spans: false,
        }
    }

    /// Returns `true` when two positions belong to one cell.
    fn same(&self, row: usize, a: usize, b: usize) -> bool {
        let line = &self.owner[row];
        line[a].is_some() && line[a] == line[b]
    }
}

/// The lines of each cell of one row.
type RowLines = Vec<Vec<Text>>;

/// The documents of the header cells and of the body cells.
type CellDocs = (Option<Vec<Doc>>, Vec<Vec<Doc>>);

/// Renders a cell document as lines at a width.
fn doc_lines(doc: &Doc, width: Option<usize>) -> Vec<Text> {
    let text = doc.render(width);
    let text = text.trim_end_matches('\n');
    if text.is_empty() {
        Vec::new()
    } else {
        text.split('\n').map(|l| Text::new(l.trim_end())).collect()
    }
}

/// Fits the natural widths of grid columns within a line of `columns`
/// characters.
fn fit_grid_widths(natural: &[usize], columns: usize) -> Vec<usize> {
    fit_widths(natural, columns.saturating_sub(3 * natural.len() + 1))
}

/// Fits the natural widths within `room` characters. Give each long column
/// the same share and redistribute the room that short columns do not use.
fn fit_widths(natural: &[usize], mut room: usize) -> Vec<usize> {
    let mut remaining = natural.len();
    let mut sorted = natural.to_vec();
    sorted.sort_cold();
    for width in sorted {
        let share = room / remaining;
        if width > share {
            break;
        }
        room -= width;
        remaining -= 1;
    }
    let share = room.checked_div(remaining).unwrap_or(usize::MAX);
    natural.iter().map(|width| (*width).min(share)).collect()
}

fn cell_width(doc: &Doc, width: Option<usize>) -> usize {
    doc_lines(doc, width)
        .iter()
        .map(|line| real_length(line))
        .max()
        .unwrap_or(0)
        .max(1)
}

/// Renders a grid table with cell text supplied by the calling writer.
///
/// Set `header_rule` to mark the header with an equals sign. Muse uses a
/// regular row separator. Table feet use equals signs in both formats.
///
/// # Errors
///
/// Returns an error if the table exceeds a limit or the cell writer fails.
pub fn render_grid_table<'t>(
    table: &'t Table,
    columns: usize,
    header_rule: bool,
    max_table_cells: usize,
    output_limit: usize,
    mut render_cell: impl FnMut(&'t Cell) -> Result<Doc>,
) -> Result<Text> {
    let column_count = table.col_specs.len();
    if column_count == 0 {
        return Ok(Text::default());
    }
    let rows = table.head.rows.len()
        + table
            .bodies
            .iter()
            .map(|body| body.head.len() + body.body.len())
            .sum::<usize>()
        + table.foot.rows.len();
    if rows.saturating_mul(column_count) > max_table_cells {
        return Err(crate::table_size_error());
    }
    let placed = layout(table, column_count);
    let mut docs = Vec::with_capacity(placed.cells.len());
    for cell in &placed.cells {
        docs.push(render_cell(cell.cell)?);
    }
    grid_span_lines(
        &grid(table),
        &placed,
        &docs,
        columns.min(crate::MAX_RUN),
        header_rule,
        output_limit,
    )
    .map(|lines| lines.join("\n").into())
}

/// The plain-text table forms.
#[derive(Clone, Copy)]
enum Kind {
    Simple,
    Pipe,
    Multiline,
    Grid,
}

/// Returns `true` when the cell holds at most one `Plain` or `Para` block.
fn is_simple_cell(cell: &Cell) -> bool {
    match cell.content.as_slice() {
        [] => true,
        [Block::Plain(inlines) | Block::Para(inlines)] => {
            !inlines.iter().any(|i| matches!(i, Inline::LineBreak))
        }
        _ => false,
    }
}

impl W<'_> {
    pub(crate) fn table(&mut self, block: &Block, table: &Table) -> Result<Doc> {
        let blank = Cell {
            attr: Attr::default(),
            align: Alignment::AlignDefault,
            row_span: 1,
            col_span: 1,
            content: Vec::new(),
        };
        let columns = table.col_specs.len();
        let rows = table.head.rows.len()
            + table
                .bodies
                .iter()
                .map(|b| b.head.len() + b.body.len())
                .sum::<usize>()
            + table.foot.rows.len();
        if rows.saturating_mul(columns) > self.max_table_cells {
            return Err(crate::table_size_error());
        }
        let placed = layout(table, columns);
        let many_heads = table.head.rows.len() > 1;
        let regular = |g: &Grid<'_>| {
            g.head
                .iter()
                .chain(g.body.iter())
                .all(|row| row.len() == columns)
        };
        let first = grid(table);
        // With no span, Pandoc fills short rows with empty cells, and the
        // header rows after the first one go to the body.
        let g = if !first.has_spans && (many_heads || !regular(&first)) {
            placed.positions(&first, &blank)
        } else {
            first
        };
        let rows_ok = regular(&g);
        let all_simple = g
            .head
            .iter()
            .chain(g.body.iter())
            .flatten()
            .all(|cell| is_simple_cell(cell));
        let no_widths = g.widths.iter().all(|w| *w == 0.0);
        // Markua has no table extensions and always writes pipe tables.
        let pipe = self.has(Extension::PipeTables) || self.variant == crate::Variant::Markua;
        let plain_ok = rows_ok && !g.has_spans && columns > 0;
        // Only grid and pipe tables can show a table foot.
        let no_foot = g.foot_start.is_none();
        let (kind, indented) = if !plain_ok {
            (None, false)
        } else if !no_foot && self.has(Extension::GridTables) {
            (Some(Kind::Grid), false)
        } else if all_simple && no_widths && no_foot && self.has(Extension::SimpleTables) {
            (Some(Kind::Simple), true)
        } else if all_simple && no_widths && pipe {
            (Some(Kind::Pipe), false)
        } else if no_foot
            && !g.body.is_empty()
            && self.has(Extension::MultilineTables)
            && g.head
                .iter()
                .chain(g.body.iter())
                .flatten()
                .all(|c| matches!(c.content.as_slice(), [] | [Block::Plain(_)]))
        {
            (Some(Kind::Multiline), true)
        } else if self.has(Extension::GridTables) {
            (Some(Kind::Grid), false)
        } else if all_simple && pipe {
            (Some(Kind::Pipe), false)
        } else {
            (None, false)
        };
        // Pandoc 3.13 writes the caption before the cells, so the notes of
        // the caption come first. An HTML table also writes the caption in
        // Markdown first: its notes stay in the note list.
        let caption_doc = self.caption_doc(table)?;
        let Some(kind) = kind else {
            let spans_ok = !plain_ok && columns > 0;
            let lines = if spans_ok && self.has(Extension::GridTables) {
                self.span_grid_lines(&g, &placed)?
            } else if self.has(Extension::RawHtml) {
                // A blank line would end the HTML block in Markdown.
                let html = self.html_text(std::slice::from_ref(block))?;
                return Ok(literal(crate::blocks::mark_blank_lines(&html)) + blankline());
            } else if spans_ok && all_simple && pipe {
                self.pipe_lines(&placed.positions(&g, &blank))?
            } else {
                let depth = self.max_depth.saturating_sub(self.depth);
                let message = if crate::deeper_than(std::slice::from_ref(block), depth) {
                    "...".into()
                } else {
                    weavon_native::show_block(block, depth)
                };
                self.messages.push(LogMessage::BlockNotRendered(message));
                return Ok(literal("[TABLE]") + caption_doc);
            };
            if lines.is_empty() {
                return Ok(caption_doc);
            }
            return Ok(literal(lines.join("\n")) + cr() + caption_doc);
        };
        let lines = match kind {
            Kind::Simple => self.simple_lines(&g)?,
            Kind::Pipe => self.pipe_lines(&g)?,
            Kind::Multiline => self.multiline_lines(&g)?,
            Kind::Grid if many_heads => self.span_grid_lines(&g, &placed)?,
            Kind::Grid => self.grid_lines(&g)?,
        };
        if lines.is_empty() {
            return Ok(caption_doc);
        }
        let body = literal(lines.join("\n")) + cr();
        let has_head = g
            .head
            .as_ref()
            .is_some_and(|cells| !cells.iter().all(|c| c.content.is_empty()));
        Ok(if indented {
            let lead = if matches!(kind, Kind::Simple) && has_head {
                cr()
            } else {
                empty()
            };
            lead + nest(2, body + caption_doc) + blankline()
        } else {
            body + caption_doc
        })
    }

    /// Builds the caption that follows a table, with the blank lines around
    /// it: the lines of the caption joined by line breaks, then the
    /// attributes of the table.
    fn caption_doc(&mut self, table: &Table) -> Result<Doc> {
        // Pandoc escapes no list marker at the start of a caption line.
        let lines = self.caption_lines(&table.caption.long, (false, false))?;
        if lines.empty {
            return Ok(blankline());
        }
        let mut caption = lines.doc;
        if !table.attr.is_empty() {
            caption = caption.spaced(literal(crate::inlines::attr_text(
                &self.prefixed(&table.attr),
            )));
        }
        Ok(if self.has(Extension::TableCaptions) {
            blankline() + literal(": ") + caption + blankline()
        } else {
            blankline() + caption + blankline()
        })
    }

    /// Builds the document of the content of a cell.
    fn cell_doc(&mut self, cell: &Cell) -> Result<Doc> {
        self.in_table = true;
        self.list_level += 1;
        let doc = self.block_list(&cell.content);
        self.list_level -= 1;
        self.in_table = false;
        doc
    }

    /// Builds the documents of all cells once, so that a table can render
    /// them at more than one width without building nested tables again.
    fn cell_docs(&mut self, g: &Grid<'_>) -> Result<CellDocs> {
        let mut head = None;
        if let Some(row) = &g.head {
            let mut cells = Vec::new();
            for cell in row {
                cells.push(self.cell_doc(cell)?);
            }
            head = Some(cells);
        }
        let mut body = Vec::new();
        for row in &g.body {
            let mut cells = Vec::new();
            for cell in row {
                cells.push(self.cell_doc(cell)?);
            }
            body.push(cells);
        }
        Ok((head, body))
    }

    /// Renders the cell documents at the column widths.
    fn rows_lines(
        docs: &CellDocs,
        widths: Option<&[usize]>,
        keep_empty_head: bool,
    ) -> (Option<RowLines>, Vec<RowLines>) {
        let width_of = |index: usize| widths.and_then(|w| w.get(index).copied());
        let row_lines = |row: &[Doc]| -> RowLines {
            row.iter()
                .enumerate()
                .map(|(index, doc)| doc_lines(doc, width_of(index)))
                .collect()
        };
        let head = docs
            .0
            .as_deref()
            .filter(|cells| keep_empty_head || cells.iter().any(|c| !c.is_empty()))
            .map(row_lines);
        let body = docs.1.iter().map(|row| row_lines(row)).collect();
        (head, body)
    }

    fn natural_widths<T>(
        head: &Option<Vec<T>>,
        body: &[Vec<T>],
        columns: usize,
        cell_width: impl Fn(&T) -> usize,
    ) -> Vec<usize> {
        let mut widths = vec![0usize; columns];
        for row in head.iter().chain(body.iter()) {
            for (index, cell) in row.iter().enumerate() {
                if let Some(slot) = widths.get_mut(index) {
                    *slot = (*slot).max(cell_width(cell));
                }
            }
        }
        widths
    }

    fn rendered_widths(head: &Option<RowLines>, body: &[RowLines], columns: usize) -> Vec<usize> {
        Self::natural_widths(head, body, columns, |cell| {
            cell.iter().map(|line| real_length(line)).max().unwrap_or(0)
        })
    }

    /// Lays out the lines of one row with aligned columns separated by a space.
    fn aligned_row(g: &Grid<'_>, widths: &[usize], cells: &[Vec<Text>]) -> Vec<Text> {
        let height = cells.iter().map(Vec::len).max().unwrap_or(0).max(1);
        let mut out = Vec::new();
        for line in 0..height {
            let mut parts = Vec::new();
            for (index, cell) in cells.iter().enumerate() {
                let align = g
                    .aligns
                    .get(index)
                    .copied()
                    .unwrap_or(Alignment::AlignDefault);
                let width = widths.get(index).copied().unwrap_or(0);
                let text = cell.get(line).map_or("", Text::as_str);
                parts.push(pad_text(align, width, text));
            }
            if let Some(last) = parts.last_mut() {
                let trimmed = Text::new(last.trim_end());
                *last = trimmed;
            }
            out.push(parts.join(" ").into());
        }
        out
    }

    fn simple_lines(&mut self, g: &Grid<'_>) -> Result<Vec<Text>> {
        let mut docs = self.cell_docs(g)?;
        if g.head
            .as_ref()
            .is_some_and(|cells| cells.iter().all(|c| c.content.is_empty()))
        {
            docs.0 = None;
        }
        let (head, body) = Self::rows_lines(&docs, None, false);
        let columns = g.aligns.len();
        // The document width includes spaces that the renderer trims.
        let widths: Vec<usize> = Self::natural_widths(&docs.0, &docs.1, columns, Doc::offset)
            .iter()
            .map(|w| w + 2)
            .collect();
        let dashes: Vec<String> = widths.iter().map(|w| "-".repeat(*w)).collect();
        let dashes: Text = dashes.join(" ").into();
        let mut lines = Vec::new();
        match &head {
            Some(cells) => {
                lines.extend(
                    Self::aligned_row(g, &widths, cells)
                        .into_iter()
                        .filter(|l| !l.is_empty()),
                );
                lines.push(dashes.clone());
            }
            None => lines.push(dashes.clone()),
        }
        for row in &body {
            lines.extend(
                Self::aligned_row(g, &widths, row)
                    .into_iter()
                    .filter(|l| !l.is_empty()),
            );
        }
        if head.is_none() {
            lines.push(dashes);
        }
        Ok(lines)
    }

    /// The column widths from the relative widths of the table: a part of
    /// `room` characters less `border`, and at least the longest word of the
    /// column plus `pad`.
    fn relative_widths(
        g: &Grid<'_>,
        docs: &CellDocs,
        room: i64,
        border: usize,
        pad: usize,
    ) -> Option<Vec<usize>> {
        if g.widths.iter().all(|w| *w == 0.0) {
            return None;
        }
        let columns = g.aligns.len();
        let (head, body) = Self::rows_lines(docs, Some(&vec![1; columns]), false);
        let words = Self::rendered_widths(&head, &body, columns);
        Some(
            g.widths
                .iter()
                .zip(words)
                .map(|(w, word)| {
                    let chars = (room.max(0) as f64 * w).floor();
                    let chars = if chars.is_finite() && chars > 0.0 {
                        (chars as usize).min(crate::MAX_RUN)
                    } else {
                        0
                    };
                    chars.saturating_sub(border).max(word + pad).max(1)
                })
                .collect(),
        )
    }

    fn multiline_lines(&mut self, g: &Grid<'_>) -> Result<Vec<Text>> {
        let mut docs = self.cell_docs(g)?;
        if g.head
            .as_ref()
            .is_some_and(|cells| cells.iter().all(|c| c.content.is_empty()))
        {
            docs.0 = None;
        }
        let relative = Self::relative_widths(g, &docs, self.opts.columns.saturating_sub(1), 0, 2);
        let (head, body) = Self::rows_lines(&docs, relative.as_deref(), false);
        let columns = g.aligns.len();
        let widths: Vec<usize> = match &relative {
            Some(widths) => widths.clone(),
            None => Self::natural_widths(&docs.0, &docs.1, columns, Doc::offset)
                .iter()
                .map(|w| w + 2)
                .collect(),
        };
        let total = widths.iter().sum::<usize>() + widths.len().saturating_sub(1);
        let dashes: Text = widths
            .iter()
            .map(|w| "-".repeat(*w))
            .collect::<Vec<_>>()
            .join(" ")
            .into();
        // A headless table has no header line, so its borders show the columns.
        let border: Text = if head.is_some() {
            "-".repeat(total).into()
        } else {
            dashes.clone()
        };
        let mut lines = vec![border.clone()];
        if let Some(cells) = &head {
            lines.extend(Self::aligned_row(g, &widths, cells));
            lines.push(dashes);
        }
        for (index, row) in body.iter().enumerate() {
            if index > 0 {
                lines.push(Text::default());
            }
            lines.extend(Self::aligned_row(g, &widths, row));
        }
        if body.len() == 1 {
            lines.push(Text::default());
        }
        lines.push(border);
        Ok(lines)
    }

    fn pipe_lines(&mut self, g: &Grid<'_>) -> Result<Vec<Text>> {
        let docs = self.cell_docs(g)?;
        let columns = g.aligns.len();
        let natural: Vec<usize> = Self::natural_widths(&docs.0, &docs.1, columns, Doc::offset)
            .iter()
            .map(|w| (*w).max(3))
            .collect();
        // A table that is wider than the line gets no padding. Its separator
        // can show the relative column widths.
        let padded = natural.iter().sum::<usize>() <= crate::run_length(self.opts.columns);
        let widths: Vec<usize> = if padded {
            natural
        } else if !matches!(
            self.variant,
            crate::Variant::Commonmark | crate::Variant::Markua
        ) && g.widths.iter().any(|w| *w > 0.0)
        {
            let room = self
                .opts
                .columns
                .saturating_sub(i64::try_from(columns).unwrap_or(i64::MAX))
                .saturating_sub(1);
            g.widths
                .iter()
                .map(|w| {
                    let chars = (room as f64 * w).floor();
                    if chars.is_finite() && chars > 0.0 {
                        (chars as usize).min(crate::MAX_RUN)
                    } else {
                        0
                    }
                })
                .collect()
        } else {
            vec![2; columns]
        };
        let align_of = |index: usize| {
            g.aligns
                .get(index)
                .copied()
                .unwrap_or(Alignment::AlignDefault)
        };
        let make_row = |cells: &[Doc]| -> Text {
            let mut row = literal("|");
            for index in 0..columns {
                let cell = cells.get(index).cloned().unwrap_or_else(empty);
                let inner = nowrap(literal(" ") + chomp(cell) + literal(" "));
                if padded {
                    let width = widths.get(index).copied().unwrap_or(3) + 2;
                    row += match align_of(index) {
                        Alignment::AlignRight => rblock(width, inner),
                        Alignment::AlignCenter => cblock(width, inner),
                        Alignment::AlignLeft | Alignment::AlignDefault => lblock(width, inner),
                    } + vfill("");
                } else {
                    row += inner;
                }
                row += literal("|");
            }
            row.render(None).into()
        };
        let mut sep = Text::from("|");
        for (index, width) in widths.iter().enumerate() {
            let cell = match align_of(index) {
                Alignment::AlignLeft => format!(":{}", "-".repeat(width + 1)),
                Alignment::AlignRight => format!("{}:", "-".repeat(width + 1)),
                Alignment::AlignCenter => format!(":{}:", "-".repeat(*width)),
                Alignment::AlignDefault => "-".repeat(width + 2),
            };
            sep.push_str(&cell);
            sep.push('|');
        }
        let empty_head = vec![empty(); columns];
        let mut lines = vec![make_row(docs.0.as_deref().unwrap_or(&empty_head)), sep];
        for row in &docs.1 {
            lines.push(make_row(row));
        }
        Ok(lines)
    }
}

/// Pads one line of text to a width with the alignment.
fn pad_text(align: Alignment, width: usize, text: &str) -> Text {
    let gap = width.saturating_sub(real_length(text));
    match align {
        Alignment::AlignRight => format!("{}{text}", " ".repeat(gap)).into(),
        Alignment::AlignCenter => {
            let left = gap / 2;
            format!("{}{text}{}", " ".repeat(left), " ".repeat(gap - left)).into()
        }
        Alignment::AlignLeft | Alignment::AlignDefault => {
            format!("{text}{}", " ".repeat(gap)).into()
        }
    }
}
