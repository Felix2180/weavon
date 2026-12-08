use weavon_ast::{Alignment, Block, Cell, ColWidth, Row, Table};
use weavon_core::LogMessage;
use weavon_layout::{Doc, blankline, chomp, cr, empty, hcat, hsep, literal, vcat, vsep};

use super::Renderer;

impl Renderer<'_> {
    pub(super) fn table(
        &mut self,
        table: &Table,
        list: super::blocks::ListDepth,
        level: usize,
    ) -> Doc {
        if level > 1 {
            return empty();
        }
        if level == 1
            && table
                .head
                .rows
                .iter()
                .chain(
                    table
                        .bodies
                        .iter()
                        .flat_map(|body| body.head.iter().chain(&body.body)),
                )
                .chain(&table.foot.rows)
                .flat_map(|row| &row.cells)
                .any(|cell| {
                    cell.content
                        .iter()
                        .any(|block| matches!(block, Block::Table(_)))
                })
        {
            self.messages
                .push(LogMessage::BlockNotRendered(show_table(table)));
        }
        let width: f64 = table
            .col_specs
            .iter()
            .filter_map(|column| match column.width {
                ColWidth::ColWidth(width) => Some(width),
                _ => None,
            })
            .sum();
        let mut percentages: Vec<_> = table
            .col_specs
            .iter()
            .map(|column| match column.width {
                ColWidth::ColWidth(col) if width > 0.0 => {
                    Some((100.0 * col / width).floor() as i64)
                }
                _ => None,
            })
            .collect();
        let remaining = 100_i64.saturating_sub(
            percentages
                .iter()
                .flatten()
                .copied()
                .fold(0_i64, i64::saturating_add),
        );
        if let Some(first) = percentages.iter_mut().flatten().next() {
            *first = first.saturating_add(remaining);
        }
        let columns = table
            .col_specs
            .iter()
            .zip(percentages)
            .map(|(column, percent)| {
                let align = alignment(column.align);
                match percent {
                    Some(percent) => weavon_data::wrap_i64(align, percent, "%"),
                    None => align.to_owned(),
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        let mut attributes = String::new();
        let width_percent = (width * 100.0).floor() as i64;
        if width_percent > 0 {
            attributes.push_str(&weavon_data::wrap_i64("width=\"", width_percent, "%\","));
        }
        attributes.push_str(&weavon_data::concat3("cols=\"", &columns, "\","));
        let header = !table.head.rows.is_empty();
        let footer = !table.foot.rows.is_empty();
        if header || footer {
            let options = match (header, footer) {
                (true, true) => "header,footer",
                (true, false) => "header",
                _ => "footer",
            };
            attributes.push_str(&weavon_data::concat3("options=\"", options, "\","));
        }
        let marker = if level == 0 { '|' } else { '!' };
        let fence = weavon_data::concat2((marker).encode_utf8(&mut [0; 4]), "===");
        let mut output = vec![
            self.caption(&table.caption, level),
            literal(weavon_data::concat3("[", &attributes, "]")),
            literal(&fence),
        ];
        let mut head_rows = self.table_rows(
            table,
            &table.head.rows.iter().collect::<Vec<_>>(),
            list,
            level,
            marker,
            Section::Head,
        );
        let head_row = if head_rows.is_empty() {
            None
        } else {
            Some(head_rows.remove(0))
        };
        let mut body_rows = head_rows;
        for body in &table.bodies {
            let rows = body.head.iter().chain(&body.body).collect::<Vec<_>>();
            body_rows.extend(self.table_rows(table, &rows, list, level, marker, Section::Body));
        }
        let mut foot_rows = self.table_rows(
            table,
            &table.foot.rows.iter().collect::<Vec<_>>(),
            list,
            level,
            marker,
            Section::Foot,
        );
        let foot_row = foot_rows.pop();
        body_rows.extend(foot_rows);
        let is_wide = self.width().is_some_and(|columns| {
            head_row
                .iter()
                .chain(&body_rows)
                .chain(&foot_row)
                .any(|row| row.offset() > columns)
        });
        if let Some(row) = head_row {
            output.push(row);
        }
        if !body_rows.is_empty() {
            output.push(if is_wide {
                vsep(body_rows)
            } else {
                vcat(body_rows)
            });
        }
        if let Some(row) = foot_row {
            output.push(row);
        }
        output.push(literal(fence));
        vcat(output)
    }

    #[allow(clippy::too_many_arguments)]
    fn table_rows(
        &mut self,
        table: &Table,
        rows: &[&Row],
        list: super::blocks::ListDepth,
        level: usize,
        marker: char,
        section: Section,
    ) -> Vec<Doc> {
        let rows = visible_rows(rows, table.col_specs.len(), section);
        rows.iter()
            .map(|row| self.row(row, list, level, marker))
            .collect()
    }

    fn row(
        &mut self,
        cells: &[Placement<'_>],
        list: super::blocks::ListDepth,
        level: usize,
        marker: char,
    ) -> Doc {
        let mut rendered = Vec::with_capacity(cells.len());
        for cell in cells {
            let rows = cell.rows;
            let cols = cell.cols;
            let (align, complex, content) = if let Some(cell) = cell.content {
                let complex = !cell.content.is_empty()
                    && !matches!(cell.content.as_slice(), [Block::Plain(_) | Block::Para(_)])
                    && !(level > 0
                        && cell
                            .content
                            .iter()
                            .all(|block| matches!(block, Block::Table(_))));
                (
                    cell.align,
                    complex,
                    chomp(self.blocks(&cell.content, list, level + 1)),
                )
            } else {
                (Alignment::AlignDefault, false, empty())
            };
            let mut prefix = String::new();
            if cols > 1 {
                prefix.push_str(&cols.to_string());
            }
            if rows > 1 {
                prefix.push_str(&weavon_data::prefix_u64(".", (rows) as u64));
            }
            if cols > 1 || rows > 1 {
                prefix.push('+');
            }
            prefix.push_str(alignment(align));
            if complex {
                prefix.push('a');
            }
            prefix.push(marker);
            let cell_doc = if complex {
                hcat([literal(prefix), cr(), content, blankline()])
            } else {
                hcat([literal(prefix), content])
            };
            rendered.push(cell_doc);
        }
        hsep(rendered)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Head,
    Body,
    Foot,
}

struct Placement<'a> {
    content: Option<&'a Cell>,
    cols: usize,
    rows: usize,
}

// First place the original cells. Then shorten row spans when rows disappear.
fn visible_rows<'a>(rows: &[&'a Row], width: usize, section: Section) -> Vec<Vec<Placement<'a>>> {
    let mut occupied = vec![0_usize; width];
    let mut placed = Vec::new();
    let mut count = vec![0_usize; rows.len() + 1];
    for (index, row) in rows.iter().enumerate() {
        let mut cells = Vec::new();
        let mut cols = 0;
        for cell in &row.cells {
            while occupied.get(cols).is_some_and(|until| *until > index) {
                cols += 1;
            }
            let end = index
                .saturating_add(cell.row_span.max(1) as usize)
                .min(rows.len());
            let span = cell.col_span.max(1) as usize;
            for until in occupied.iter_mut().skip(cols).take(span) {
                *until = end;
            }
            cells.push((cols, cell, end));
            cols = cols.saturating_add(span);
        }
        let visible = !cells.is_empty() || occupied.iter().all(|until| *until <= index);
        count[index + 1] = count[index] + usize::from(visible);
        if visible {
            placed.push((index, cells));
        }
    }
    let end = placed
        .len()
        .saturating_sub(usize::from(section == Section::Foot));
    let mut output = Vec::with_capacity(placed.len());
    let mut spans = vec![(0, 0, 0); width];
    let mut original_spans = vec![0_usize; width];
    for (row, (original, cells)) in placed.into_iter().enumerate() {
        let mut result = Vec::new();
        let mut col = 0;
        if cells.is_empty() {
            fill_gaps(&mut result, &spans, &mut col, width, row);
        } else {
            for (start, cell, original_end) in cells {
                fill_gaps(&mut result, &spans, &mut col, start, row);
                let cols = cell.col_span.max(1) as usize;
                let span_end = if section == Section::Head {
                    row + 1
                } else {
                    count[original_end].min(end).max(count[original] + 1)
                };
                result.push(Placement {
                    content: Some(cell),
                    cols,
                    rows: span_end - row,
                });
                for span in spans.iter_mut().skip(start).take(cols) {
                    *span = (span_end, start, cols);
                }
                for orig in original_spans.iter_mut().skip(start).take(cols) {
                    *orig = original_end;
                }
                col = start.saturating_add(cols);
            }
            while col < width && original_spans[col] > original && spans[col].0 <= row {
                let (_, start, size) = spans[col];
                let cols = if col == start {
                    size.max(1).min(width - col)
                } else {
                    1
                };
                result.push(Placement {
                    content: None,
                    rows: 1,
                    cols,
                });
                col += cols;
            }
        }
        output.push(result);
    }
    output
}

fn fill_gaps(
    output: &mut Vec<Placement<'_>>,
    spans: &[(usize, usize, usize)],
    col: &mut usize,
    end: usize,
    row: usize,
) {
    while *col < end && *col < spans.len() {
        let (until, start, size) = spans[*col];
        if until > row {
            *col += 1;
            continue;
        }
        let cols = if *col == start {
            size.max(1).min(end - *col)
        } else {
            1
        };
        output.push(Placement {
            content: None,
            rows: 1,
            cols,
        });
        *col += cols;
    }
}

fn alignment(value: Alignment) -> &'static str {
    match value {
        Alignment::AlignLeft => "<",
        Alignment::AlignCenter => "^",
        Alignment::AlignRight => ">",
        Alignment::AlignDefault => "",
    }
}

/// Shows the table as the Haskell function `show` does, as Pandoc reports
/// it. [`write`](super::write) checks the nesting depth first.
fn show_table(table: &Table) -> weavon_ast::Text {
    weavon_native::show_block(&Block::Table(Box::new(table.clone())), usize::MAX)
}
