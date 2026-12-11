use super::*;

/// Fast path for rendering a plain single-line ASCII table cell into `out`.
///
/// Returns `true` if the cell was emitted directly without falling back to the
/// general inline writer.
pub fn try_render_plain_cell_fast(
    out: &mut Sink,
    buf: &mut String,
    open_full: &str,
    close_tag: &str,
    inlines: &[Inline],
    wraps: bool,
    limit: usize,
) -> bool {
    let mask = if wraps {
        TEXT_ONLY_MASK
    } else {
        TEXT_ONLY_MASK & !4
    };
    if let [Inline::Str(text)] = inlines
        && (text_flags(text) & mask) == 0
        && open_full.len() + text.len() + 5 <= limit
    {
        let total = open_full.len() + text.len() + 5;
        out.text_parts_sized(&[open_full, text.as_str(), close_tag], total, total);
        return true;
    }
    let max_buf = limit.min(256);
    if !inlines.is_empty() && open_full.len() + close_tag.len() < max_buf {
        buf.clear();
        buf.push_str(open_full);
        let mut ok = true;
        let mut prev_space = true;
        for inline in inlines {
            match inline {
                Inline::Str(text) if !text.is_empty() => {
                    if buf.len() + text.len() + close_tag.len() > max_buf
                        || (text_flags(text) & mask) != 0
                    {
                        ok = false;
                        break;
                    }
                    buf.push_str(text);
                    prev_space = false;
                }
                Inline::Space if !wraps || !prev_space => {
                    if buf.len() + 1 + close_tag.len() > max_buf {
                        ok = false;
                        break;
                    }
                    buf.push(' ');
                    prev_space = true;
                }
                Inline::SoftBreak if wraps && !prev_space => {
                    if buf.len() + 1 + close_tag.len() > max_buf {
                        ok = false;
                        break;
                    }
                    buf.push(' ');
                    prev_space = true;
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if ok && (!wraps || !prev_space) {
            buf.push_str(close_tag);
            out.text_sized(buf, buf.len());
            return true;
        }
    }
    false
}

/// Attempts to render an entire simple `<tr>...</tr>` row of plain ASCII
/// single-line cells directly into `out`.
///
/// Returns `true` if the entire row was emitted, or `false` (leaving `out`
/// untouched) if any cell needs the general renderer.
#[allow(
    clippy::too_many_arguments,
    reason = "the sink, the buffer, the row and the layout flags are separate inputs"
)]
pub fn try_render_raw_row_fast(
    out: &mut Sink,
    buf: &mut String,
    row: &Row,
    col_specs: &[ColSpec],
    row_heads: usize,
    html5: bool,
    wraps: bool,
    limit: usize,
) -> bool {
    if !row.attr.is_empty() {
        return false;
    }
    let max_buf = limit.min(256);
    for (column, cell) in row.cells.iter().enumerate() {
        if !cell.attr.is_empty() {
            return false;
        }
        let [Block::Plain(inlines)] = cell.content.as_slice() else {
            return false;
        };
        if inlines.is_empty() {
            return false;
        }
        let is_th = column < row_heads;
        let align = match cell.align {
            Alignment::AlignDefault => col_specs
                .get(column)
                .map_or(Alignment::AlignDefault, |spec| spec.align),
            other => other,
        };
        let open_len = cell_open_tag(is_th, html5, align).len();
        if let [Inline::Str(text)] = inlines.as_slice() {
            let ok = text.bytes().all(|b| {
                (0x20..=0x7e).contains(&b)
                    && !matches!(b, b'&' | b'<' | b'>')
                    && (!wraps || b != b' ')
            });
            if !ok || open_len + text.len() + 5 > limit {
                return false;
            }
        } else {
            let mut total = open_len + 5;
            if total >= max_buf {
                return false;
            }
            let mut prev_space = true;
            for inline in inlines {
                match inline {
                    Inline::Str(text) if !text.is_empty() => {
                        let bytes = text.as_bytes();
                        total += bytes.len();
                        if total > max_buf
                            || !bytes.iter().all(|&b| {
                                (0x20..=0x7e).contains(&b)
                                    && !matches!(b, b'&' | b'<' | b'>')
                                    && (!wraps || b != b' ')
                            })
                        {
                            return false;
                        }
                        prev_space = false;
                    }
                    Inline::Space if !wraps || !prev_space => {
                        total += 1;
                        if total > max_buf {
                            return false;
                        }
                        prev_space = true;
                    }
                    Inline::SoftBreak if wraps && !prev_space => {
                        total += 1;
                        if total > max_buf {
                            return false;
                        }
                        prev_space = true;
                    }
                    _ => return false,
                }
            }
            if wraps && prev_space {
                return false;
            }
        }
    }
    out.cr();
    out.text_sized("<tr>", 4);
    out.newline();
    for (column, cell) in row.cells.iter().enumerate() {
        out.cr();
        let is_th = column < row_heads;
        let align = match cell.align {
            Alignment::AlignDefault => col_specs
                .get(column)
                .map_or(Alignment::AlignDefault, |spec| spec.align),
            other => other,
        };
        let open_full = cell_open_tag(is_th, html5, align);
        let close_tag = if is_th { "</th>" } else { "</td>" };
        if let [Block::Plain(inlines)] = cell.content.as_slice() {
            let _ =
                try_render_plain_cell_fast(out, buf, open_full, close_tag, inlines, wraps, limit);
        }
    }
    out.cr();
    out.text_sized("</tr>", 5);
    true
}

fn append_simple_grid_rows(
    buf: &mut String,
    rows: &[Row],
    col_specs: &[ColSpec],
    row_heads: usize,
    html5: bool,
    wraps: bool,
    limit: usize,
) -> bool {
    let columns = col_specs.len();
    let mask = if wraps {
        TEXT_ONLY_MASK
    } else {
        TEXT_ONLY_MASK & !4
    };
    let max_buf = limit.min(256);
    for row in rows {
        if !row.attr.is_empty() || row.cells.len() != columns {
            return false;
        }
        buf.push_str("<tr>\n");
        for (column, cell) in row.cells.iter().enumerate() {
            if !cell.attr.is_empty() || cell.row_span > 1 || cell.col_span > 1 {
                return false;
            }
            let [Block::Plain(inlines)] = cell.content.as_slice() else {
                return false;
            };
            if inlines.is_empty() {
                return false;
            }
            let is_th = column < row_heads;
            let align = match cell.align {
                Alignment::AlignDefault => col_specs
                    .get(column)
                    .map_or(Alignment::AlignDefault, |spec| spec.align),
                other => other,
            };
            let open_full = cell_open_tag(is_th, html5, align);
            let close_tag = if is_th { "</th>" } else { "</td>" };
            let cell_start = buf.len();
            buf.push_str(open_full);
            if let [Inline::Str(text)] = inlines.as_slice() {
                if (text_flags(text) & mask) != 0 || open_full.len() + text.len() + 5 > limit {
                    return false;
                }
                buf.push_str(text);
            } else {
                let mut prev_space = true;
                for inline in inlines {
                    match inline {
                        Inline::Str(text) if !text.is_empty() => {
                            if (text_flags(text) & mask) != 0 {
                                return false;
                            }
                            buf.push_str(text);
                            prev_space = false;
                        }
                        Inline::Space if !wraps || !prev_space => {
                            buf.push(' ');
                            prev_space = true;
                        }
                        Inline::SoftBreak if wraps && !prev_space => {
                            buf.push(' ');
                            prev_space = true;
                        }
                        _ => return false,
                    }
                    if buf.len() - cell_start + 5 > max_buf {
                        return false;
                    }
                }
                if wraps && prev_space {
                    return false;
                }
            }
            buf.push_str(close_tag);
            buf.push('\n');
        }
        buf.push_str("</tr>\n");
    }
    true
}

/// Attempts to render an entire simple pipe/grid table (no table/caption/section
/// attributes, no explicit column widths, single body, no foot, plain ASCII cells)
/// directly in `weavon-html-core` (`"s"`) in a single pass via `text_ascii_multiline`.
pub fn try_render_simple_table_fast(
    out: &mut Sink,
    buf: &mut String,
    table: &Table,
    max_table_cells: usize,
    html5: bool,
    wraps: bool,
    limit: usize,
) -> bool {
    if !table.attr.is_empty()
        || !table.caption.long.is_empty()
        || !table.foot.rows.is_empty()
        || table.bodies.len() != 1
        || !table.head.attr.is_empty()
    {
        return false;
    }
    let body = &table.bodies[0];
    if !body.attr.is_empty() || !body.head.is_empty() || body.row_head_columns != 0 {
        return false;
    }
    let columns = table.col_specs.len();
    let total_rows = table.head.rows.len() + body.body.len();
    if columns == 0
        || total_rows.saturating_mul(columns) > max_table_cells
        || table
            .col_specs
            .iter()
            .any(|spec| matches!(spec.width, ColWidth::ColWidth(_)))
    {
        return false;
    }
    let col_specs = &table.col_specs;
    buf.clear();
    buf.reserve(total_rows.saturating_mul(columns.saturating_mul(40) + 16) + 64);
    buf.push_str("<table>\n");
    if !table.head.rows.is_empty() {
        buf.push_str("<thead>\n");
        if !append_simple_grid_rows(
            buf,
            &table.head.rows,
            col_specs,
            usize::MAX,
            html5,
            wraps,
            limit,
        ) {
            return false;
        }
        buf.push_str("</thead>\n");
    }
    buf.push_str("<tbody>\n");
    if !body.body.is_empty()
        && !append_simple_grid_rows(buf, &body.body, col_specs, 0, html5, wraps, limit)
    {
        return false;
    }
    buf.push_str("</tbody>\n</table>");
    out.text_ascii_multiline(buf, 8);
    true
}

#[inline]
fn cell_open_tag(is_th: bool, html5: bool, align: Alignment) -> &'static str {
    match (is_th, html5, align) {
        (true, true, Alignment::AlignLeft) => "<th style=\"text-align: left;\">",
        (true, true, Alignment::AlignRight) => "<th style=\"text-align: right;\">",
        (true, true, Alignment::AlignCenter) => "<th style=\"text-align: center;\">",
        (false, true, Alignment::AlignLeft) => "<td style=\"text-align: left;\">",
        (false, true, Alignment::AlignRight) => "<td style=\"text-align: right;\">",
        (false, true, Alignment::AlignCenter) => "<td style=\"text-align: center;\">",
        (true, false, Alignment::AlignLeft) => "<th align=\"left\">",
        (true, false, Alignment::AlignRight) => "<th align=\"right\">",
        (true, false, Alignment::AlignCenter) => "<th align=\"center\">",
        (false, false, Alignment::AlignLeft) => "<td align=\"left\">",
        (false, false, Alignment::AlignRight) => "<td align=\"right\">",
        (false, false, Alignment::AlignCenter) => "<td align=\"center\">",
        (true, _, Alignment::AlignDefault) => "<th>",
        (false, _, Alignment::AlignDefault) => "<td>",
    }
}
