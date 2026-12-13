use weavon_ast::{Alignment, Cell, ColWidth, Row};

use super::*;

impl Renderer<'_> {
    pub(super) fn table(&mut self, table: &Table) -> Doc {
        let title = self.caption_content(&table.caption.long);
        let name = &table.attr.id;
        let reference = if name.is_empty() {
            String::new()
        } else {
            weavon_data::concat3(",reference={", &reference(name), "}")
        };
        let place = if title.is_empty() {
            text(weavon_data::concat3(
                "\\startplacetable[location=none",
                &reference,
                "]",
            ))
        } else {
            text("\\startplacetable[title={")
                + title
                + text(weavon_data::concat3("}", &reference, "]"))
        };
        let mut out = vec![place, cr()];
        if self.options.extensions.contains(Extension::Ntb) {
            for (index, spec) in table.col_specs.iter().enumerate() {
                if let Some(align) = table_alignment(spec.align) {
                    out.extend([
                        text(weavon_data::concat5(
                            "\\setupTABLE[column][",
                            &weavon_data::usize_str(index + 1),
                            "][align=",
                            align,
                            "]",
                        )),
                        cr(),
                    ]);
                }
            }
            out.extend([text("\\bTABLE"), cr()]);
            out.push(self.natural_rows("head", &table.head.rows, true));
            out.extend([text("\\bTABLEbody"), cr()]);
            for body in &table.bodies {
                out.push(self.natural_rows_content(&body.head, true));
                out.push(self.natural_rows_content(&body.body, false));
            }
            out.extend([text("\\eTABLEbody"), cr()]);
            out.push(self.natural_rows("foot", &table.foot.rows, false));
            out.extend([text("\\eTABLE"), cr()]);
        } else {
            out.push(text("\\startxtable") + cr());
            out.push(self.row_group("head", &table.head.rows, table));
            for body in &table.bodies {
                if !body.head.is_empty() {
                    out.push(self.row_group("body", &body.head, table));
                }
                out.push(self.row_group("body", &body.body, table));
            }
            out.push(self.row_group("foot", &table.foot.rows, table));
            out.extend([text("\\stopxtable"), cr()]);
        }
        out.extend([text("\\stopplacetable"), blankline()]);
        hcat(out)
    }

    pub(super) fn caption_content(&mut self, blocks: &[Block]) -> Doc {
        match blocks {
            [Block::Plain(items)] => {
                let body = self.inlines(items);
                if self.options.extensions.contains(Extension::Tagging) {
                    inside(text("\\bpar{}"), text("\\epar{}"), body)
                } else {
                    body
                }
            }
            _ => chomp(self.blocks(blocks)),
        }
    }

    fn table_content(&mut self, blocks: &[Block]) -> Doc {
        hcat(blocks.iter().map(|block| match block {
            Block::Plain(items) => {
                let body = self.inlines(items);
                if self.options.extensions.contains(Extension::Tagging) {
                    inside(text("\\bpar{}"), text("\\epar{}"), body)
                } else {
                    body
                }
            }
            Block::Para(items) => {
                let body = self.inlines(items);
                if self.options.extensions.contains(Extension::Tagging) {
                    inside(text("\\bpar{}"), text("\\epar{}"), body) + blankline()
                } else {
                    body + blankline()
                }
            }
            _ => self.block(block),
        }))
    }

    fn natural_rows(&mut self, group: &str, rows: &[Row], header: bool) -> Doc {
        text(weavon_data::concat2("\\bTABLE", group))
            + cr()
            + self.natural_rows_content(rows, header)
            + text(weavon_data::concat2("\\eTABLE", group))
            + cr()
    }

    fn natural_rows_content(&mut self, rows: &[Row], header: bool) -> Doc {
        let tag = if header { "TH" } else { "TD" };
        hcat(rows.iter().map(|row| {
            text("\\bTR")
                + cr()
                + hcat(row.cells.iter().map(|cell| {
                    let mut props = Vec::new();
                    if cell.col_span != 1 {
                        props.push(weavon_data::prefix_i64("nx=", cell.col_span));
                    }
                    if cell.row_span != 1 {
                        props.push(weavon_data::prefix_i64("ny=", cell.row_span));
                    }
                    if let Some(align) = table_alignment(cell.align) {
                        props.push(weavon_data::concat2("align=", align));
                    }
                    let attrs = if props.is_empty() {
                        String::new()
                    } else {
                        weavon_data::concat3("[", &(props.join(",")), "]")
                    };
                    text(weavon_data::concat4("\\b", &*tag, &attrs, " "))
                        + self.table_content(&cell.content)
                        + text(weavon_data::concat2("\\e", &*tag))
                        + cr()
                }))
                + text("\\eTR")
                + cr()
        }))
    }

    fn row_group(&mut self, name: &str, rows: &[Row], table: &Table) -> Doc {
        let mut out = vec![
            text(weavon_data::concat5("\\startxtable", name, "[", name, "]")),
            cr(),
        ];
        let mut occupancy = vec![0; table.col_specs.len()];
        for (index, row) in rows.iter().enumerate() {
            let last = index + 1 == rows.len();
            if last {
                out.extend([text("\\startxrowgroup[lastrow]"), cr()]);
            }
            out.extend([text("\\startxrow"), cr()]);
            let mut column = 0;
            for cell in &row.cells {
                while occupancy.get(column).is_some_and(|&end| end > index) {
                    column += 1;
                }
                let end = column.saturating_add(cell.col_span.max(1) as usize);
                let clipped = end.min(occupancy.len());
                let specs = if column < clipped {
                    occupancy
                        .get_mut(column..clipped)
                        .unwrap_or_default()
                        .fill(index.saturating_add(cell.row_span.max(1) as usize));
                    table.col_specs.get(column..clipped).unwrap_or_default()
                } else {
                    &[]
                };
                out.extend([self.cell(cell, specs), cr()]);
                column = end;
            }
            out.extend([text("\\stopxrow"), cr()]);
            if last {
                out.extend([text("\\stopxrowgroup"), cr()]);
            }
        }
        out.extend([text(weavon_data::concat2("\\stopxtable", name)), cr()]);
        hcat(out)
    }

    fn cell(&mut self, cell: &Cell, specs: &[weavon_ast::ColSpec]) -> Doc {
        let mut props = Vec::new();
        let alignment = if cell.align == Alignment::AlignDefault {
            specs
                .first()
                .map_or(Alignment::AlignDefault, |spec| spec.align)
        } else {
            cell.align
        };
        if let Some(align) = table_alignment(alignment) {
            props.push(weavon_data::concat2("align=", align));
        }
        let mut widths = specs
            .iter()
            .filter_map(|spec| match spec.width {
                ColWidth::ColWidth(width) => Some(width),
                ColWidth::ColWidthDefault => None,
            })
            .peekable();
        if widths.peek().is_some() {
            let width: f64 = widths.sum();
            props.push(format!("width={{{width:.2}\\textwidth}}"));
        }
        if cell.col_span != 1 {
            props.push(weavon_data::prefix_i64("nc=", cell.col_span));
        }
        if cell.row_span != 1 {
            props.push(weavon_data::prefix_i64("nr=", cell.row_span));
        }
        let body = self.table_content(&cell.content);
        let suffix = if props.is_empty() {
            String::new()
        } else {
            weavon_data::concat3("[", &(props.join(",")), "]")
        };
        text(weavon_data::concat2("\\startxcell", &suffix)) + space() + body + text(" \\stopxcell")
    }
}

fn table_alignment(alignment: Alignment) -> Option<&'static str> {
    match alignment {
        Alignment::AlignLeft => Some("right"),
        Alignment::AlignRight => Some("left"),
        Alignment::AlignCenter => Some("middle"),
        Alignment::AlignDefault => None,
    }
}
