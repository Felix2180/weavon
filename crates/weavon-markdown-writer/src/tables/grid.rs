use super::*;

pub(super) fn grid_span_lines(
    g: &Grid<'_>,
    l: &Layout<'_>,
    docs: &[Doc],
    line_columns: usize,
    no_wrap: bool,
    header_rule: bool,
    output_limit: usize,
) -> Result<Vec<Text>> {
    let columns = g.aligns.len();
    if l.owner.is_empty() {
        return Ok(Vec::new());
    }
    let relative = !g.widths.iter().all(|w| *w == 0.0);
    // The characters of a part of the line, less the border of a cell.
    let room = |part: f64| {
        let chars = (line_columns as f64 * part).floor();
        let chars = if chars.is_finite() && chars > 0.0 {
            (chars as usize).min(crate::MAX_RUN)
        } else {
            0
        };
        chars.saturating_sub(3)
    };
    let mut widths = vec![1usize; columns];
    if relative {
        for (slot, w) in widths.iter_mut().zip(&g.widths) {
            *slot = room(*w).max(1);
        }
    }
    for (placed, doc) in l.cells.iter().zip(docs) {
        if placed.cols == 1 {
            let width = if relative && !no_wrap {
                doc.min_offset().max(1)
            } else {
                doc.offset().max(1)
            };
            widths[placed.col] = widths[placed.col].max(width);
        }
    }
    for (placed, doc) in l.cells.iter().zip(docs) {
        if placed.cols > 1 {
            let span = placed.col..placed.col + placed.cols;
            let width = if relative {
                let min_w = if no_wrap {
                    doc.offset().max(1)
                } else {
                    doc.min_offset().max(1)
                };
                room(g.widths[span.clone()].iter().sum()).max(min_w)
            } else {
                doc.offset().max(1)
            };
            // Pandoc gives each spanned column the quotient plus the remainder.
            let share = width / placed.cols + width % placed.cols;
            for slot in &mut widths[span] {
                *slot = (*slot).max(share);
            }
        }
    }
    if !relative && !no_wrap {
        widths = fit_grid_widths(&widths, line_columns);
        for (placed, doc) in l.cells.iter().zip(docs) {
            let width = doc.min_offset().max(1);
            let share = width / placed.cols + width % placed.cols;
            for slot in &mut widths[placed.col..placed.col + placed.cols] {
                *slot = (*slot).max(share);
            }
        }
    }
    if widths
        .iter()
        .copied()
        .fold(1usize, |total, width| total.saturating_add(width + 3))
        > output_limit
    {
        return Err(crate::table_size_error());
    }
    let span_width =
        |p: &Placed<'_>| widths[p.col..p.col + p.cols].iter().sum::<usize>() + 3 * (p.cols - 1);
    let texts: Vec<Vec<Text>> = l
        .cells
        .iter()
        .zip(docs)
        .map(|(p, doc)| doc_lines(doc, Some(span_width(p))))
        .collect();
    let rows = l.owner.len();
    // The text of a cell that spans rows stays in its first row.
    let mut heights = vec![1usize; rows];
    for (p, text) in l.cells.iter().zip(&texts) {
        heights[p.row] = heights[p.row].max(text.len());
    }
    // Both the alignment line of a headless table (top border) and the
    // header separator (`===`) have a `+` wherever any row has a cell edge,
    // and each cell marks `:` on its own start/end column according to the
    // column alignment of its starting column.
    let top_edge: Vec<bool> = (0..columns)
        .map(|c| c > 0 && (0..rows).any(|r| !l.same(r, c - 1, c)))
        .collect();
    let mut align_left = vec![false; columns];
    let mut align_right = vec![false; columns];
    let mut mark_align = |start: usize, end: usize| match g
        .aligns
        .get(start)
        .copied()
        .unwrap_or(Alignment::AlignDefault)
    {
        Alignment::AlignLeft => align_left[start] = true,
        Alignment::AlignRight => align_right[end] = true,
        Alignment::AlignCenter => {
            align_left[start] = true;
            align_right[end] = true;
        }
        Alignment::AlignDefault => {}
    };
    for p in &l.cells {
        mark_align(p.col, p.col + p.cols - 1);
    }
    for row in &l.owner {
        for (c, slot) in row.iter().enumerate() {
            if slot.is_none() {
                mark_align(c, c);
            }
        }
    }
    let mut tops = Vec::with_capacity(rows);
    let mut y = 0;
    for height in &heights {
        tops.push(y);
        y += height + 1;
    }
    // One line of the table at height `y`: the columns where `text` holds
    // show the text of a cell, the others a border of `fill`.
    let line =
        |y: usize, above: Option<usize>, below: Option<usize>, fill: char, aligns: bool| -> Text {
            let owner = |c: usize| {
                let row = above.or(below)?;
                let index = l.owner[row][c]?;
                let shown = match (above, below) {
                    (Some(a), Some(b)) => l.owner[a][c] == l.owner[b][c],
                    _ => above == below,
                };
                shown.then_some(index)
            };
            let vertical = |row: Option<usize>, c: usize| row.is_some_and(|r| !l.same(r, c - 1, c));
            let mut out = Text::default();
            let mut c = 0;
            while c < columns {
                let shown = owner(c);
                let junction = |filled: bool| {
                    if c == 0 {
                        if filled { '+' } else { '|' }
                    } else {
                        let before = owner(c - 1);
                        let edge = if aligns {
                            top_edge[c]
                        } else {
                            vertical(above, c) || vertical(below, c)
                        };
                        match (before, shown) {
                            (Some(_), Some(_)) => '|',
                            (None, None) if !edge => fill,
                            _ => '+',
                        }
                    }
                };
                match shown {
                    Some(index) => {
                        let p = &l.cells[index];
                        out.push(junction(false));
                        let text = texts[index].get(y - tops[p.row]).map_or("", Text::as_str);
                        out.push(' ');
                        out.push_str(&pad_text(Alignment::AlignLeft, span_width(p), text));
                        out.push(' ');
                        c = p.col + p.cols;
                    }
                    None => {
                        out.push(if fill == ' ' { '|' } else { junction(true) });
                        let left = if aligns && align_left[c] { ':' } else { fill };
                        let right = if aligns && align_right[c] { ':' } else { fill };
                        out.push(left);
                        out.extend(std::iter::repeat_n(fill, widths[c]));
                        out.push(right);
                        c += 1;
                    }
                }
            }
            out.push(if fill == ' ' || owner(columns - 1).is_some() {
                '|'
            } else {
                '+'
            });
            out
        };
    let fill_after = |r: usize| {
        let foot_edge = l.foot_start.is_some_and(|f| r + 1 == f || r + 1 == rows);
        if header_rule && r + 1 == l.head_rows || foot_edge {
            '='
        } else {
            '-'
        }
    };
    let mut lines = Vec::new();
    let mut remaining = output_limit;
    let mut push_line = |text: Text| -> Result<()> {
        remaining = remaining
            .checked_sub(text.len() + usize::from(!lines.is_empty()))
            .ok_or_else(crate::table_size_error)?;
        lines.push(text);
        Ok(())
    };
    push_line(line(
        0,
        None,
        (rows > 0).then_some(0),
        '-',
        !header_rule || l.head_rows == 0,
    ))?;
    for r in 0..rows {
        for k in 0..heights[r] {
            push_line(line(tops[r] + k, Some(r), Some(r), ' ', false))?;
        }
        let below = (r + 1 < rows).then_some(r + 1);
        let aligns = header_rule && r + 1 == l.head_rows;
        push_line(line(
            tops[r] + heights[r],
            Some(r),
            below,
            fill_after(r),
            aligns,
        ))?;
    }
    Ok(lines)
}

impl W<'_> {
    /// Lays out a grid table whose cells can span rows and columns.
    pub(super) fn span_grid_lines(&mut self, g: &Grid<'_>, l: &Layout<'_>) -> Result<Vec<Text>> {
        let mut docs = Vec::with_capacity(l.cells.len());
        for placed in &l.cells {
            docs.push(self.cell_doc(placed.cell)?);
        }
        let no_wrap = matches!(self.opts.wrap_text, weavon_core::WrapOption::WrapNone)
            || self.has(Extension::HardLineBreaks);
        grid_span_lines(
            g,
            l,
            &docs,
            crate::run_length(self.opts.columns),
            no_wrap,
            true,
            usize::MAX,
        )
    }

    pub(super) fn grid_lines(&mut self, g: &Grid<'_>) -> Result<Vec<Text>> {
        if g.head.is_none() && g.body.is_empty() {
            return Ok(Vec::new());
        }
        let docs = self.cell_docs(g)?;
        let columns = g.aligns.len();
        let no_wrap = matches!(self.opts.wrap_text, weavon_core::WrapOption::WrapNone)
            || self.has(Extension::HardLineBreaks);
        let relative =
            Self::relative_widths(g, &docs, self.opts.columns, 3, 0, no_wrap).map(|mut widths| {
                // The columns without a width share the room of the others.
                let (defaults, explicit): (Vec<usize>, Vec<usize>) =
                    (0..widths.len()).partition(|&i| g.widths.get(i).is_some_and(|w| *w == 0.0));
                if defaults.is_empty() {
                    return widths;
                }
                let natural =
                    Self::natural_widths(&docs.0, &docs.1, columns, |doc| doc.offset().max(1));
                if no_wrap {
                    for &index in &defaults {
                        if let (Some(width), Some(&nat)) =
                            (widths.get_mut(index), natural.get(index))
                        {
                            *width = (*width).max(nat);
                        }
                    }
                    return widths;
                }
                let used: usize = explicit.iter().filter_map(|&i| widths.get(i)).sum();
                let room = crate::run_length(self.opts.columns)
                    .saturating_sub(3 * columns + 1)
                    .saturating_sub(used);
                let wanted: Vec<usize> = defaults
                    .iter()
                    .map(|&i| natural.get(i).copied().unwrap_or(0))
                    .collect();
                for (&index, fitted) in defaults.iter().zip(fit_widths(&wanted, room)) {
                    if let Some(width) = widths.get_mut(index) {
                        *width = (*width).max(fitted);
                    }
                }
                widths
            });
        let widths = relative.unwrap_or_else(|| {
            let natural =
                Self::natural_widths(&docs.0, &docs.1, columns, |doc| doc.offset().max(1));
            if no_wrap {
                return natural;
            }
            let mut widths = fit_grid_widths(&natural, crate::run_length(self.opts.columns));
            let minimum =
                Self::natural_widths(&docs.0, &docs.1, columns, |doc| doc.min_offset().max(1));
            for (width, minimum) in widths.iter_mut().zip(minimum) {
                *width = (*width).max(minimum).max(1);
            }
            widths
        });
        let (head, body) = Self::rows_lines(&docs, Some(&widths), true);
        let border = |fill: char, aligns: bool| -> Text {
            let mut out = Text::from("+");
            for (index, width) in widths.iter().enumerate() {
                let align = g
                    .aligns
                    .get(index)
                    .copied()
                    .unwrap_or(Alignment::AlignDefault);
                let (left, right) = match (aligns, align) {
                    (true, Alignment::AlignLeft) => (':', fill),
                    (true, Alignment::AlignRight) => (fill, ':'),
                    (true, Alignment::AlignCenter) => (':', ':'),
                    _ => (fill, fill),
                };
                out.push(left);
                out.extend(std::iter::repeat_n(fill, *width));
                out.push(right);
                out.push('+');
            }
            out
        };
        let make_row = |cells: &[Vec<Text>]| -> Vec<Text> {
            let height = cells.iter().map(Vec::len).max().unwrap_or(0).max(1);
            (0..height)
                .map(|line| {
                    let mut out = Text::from("|");
                    for index in 0..columns {
                        let width = widths.get(index).copied().unwrap_or(1);
                        let text = cells
                            .get(index)
                            .and_then(|c| c.get(line))
                            .map_or("", Text::as_str);
                        out.push_str(&format!(
                            " {} |",
                            pad_text(Alignment::AlignLeft, width, text)
                        ));
                    }
                    out
                })
                .collect()
        };
        let mut lines = Vec::new();
        match &head {
            Some(cells) => {
                lines.push(border('-', false));
                lines.extend(make_row(cells));
                lines.push(border('=', true));
            }
            None => lines.push(border('-', true)),
        }
        for (index, row) in body.iter().enumerate() {
            let foot_end = g.foot_start.is_some() && index + 1 == body.len();
            if g.foot_start == Some(index)
                && (index > 0 || g.head.is_none())
                && let Some(last) = lines.last_mut()
            {
                *last = border('=', false);
            }
            lines.extend(make_row(row));
            lines.push(border(if foot_end { '=' } else { '-' }, false));
        }
        Ok(lines)
    }
}
