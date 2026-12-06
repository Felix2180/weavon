//! Tables. The grammar was found with Pandoc 3.13 as a black box.
//! Cold grid construction and normalization live in `weavon-html-reader-cold::table`.

use weavon_ast::{Attr, Block};
pub(crate) use weavon_html_reader_cold::table::CellBudget;
use weavon_html_reader_cold::table::{
    ReadCell, ReadRow, TableBuildError, Width, build, build_cell, parse_col_width,
};

use crate::parse::{Parse, Parser, Stop};
use crate::text::{CleanAttrs, attribute, is_blank, to_attr, to_attr_excluding};
use weavon_tagsoup::CompactTokenView;

fn at_open(parser: &Parser<'_>, tag: &str) -> bool {
    matches!(parser.peek(), Some(CompactTokenView::Open(name, _)) if name == tag)
}

fn open_attr(parser: &Parser<'_>) -> Attr {
    match parser.peek() {
        Some(CompactTokenView::Open(_, attr_range)) => to_attr(&parser.clean_attrs(attr_range)),
        _ => Attr::default(),
    }
}

/// Moves over white space and comments between the parts of a table.
fn skip_blank(parser: &mut Parser<'_>) {
    while let Some(kind) = parser.peek() {
        match kind {
            CompactTokenView::Text(text) if is_blank(text) => parser.advance(),
            CompactTokenView::Comment(_) => parser.advance(),
            _ => return,
        }
    }
}

/// Reads the `table` element at the current token.
pub(crate) fn table(parser: &mut Parser<'_>, out: &mut Vec<Block>) -> Parse<()> {
    let attr = open_attr(parser);
    let table = parser.nested(|parser| {
        parser.advance();
        skip_blank(parser);
        let caption = if at_open(parser, "caption") {
            parser.blocks_in("caption")?
        } else {
            Vec::new()
        };
        skip_blank(parser);
        let widths = columns(parser)?;
        skip_blank(parser);
        let mut head = (Attr::default(), Vec::new());
        let mut pending: Option<ReadRow> = None;
        if at_open(parser, "thead") {
            head = section(parser, "thead")?;
        } else {
            while at_open(parser, "tr") {
                let first = row(parser)?;
                skip_blank(parser);
                if first.1.is_empty() {
                    continue;
                }
                if first.1.iter().all(|cell| cell.is_header) {
                    head.1.push(first);
                } else {
                    pending = Some(first);
                }
                break;
            }
        }
        skip_blank(parser);
        let mut foot: Option<(Attr, Vec<ReadRow>)> = None;
        if pending.is_none() && at_open(parser, "tfoot") {
            foot = Some(section(parser, "tfoot")?);
            skip_blank(parser);
        }
        let mut bodies: Vec<(Attr, Vec<ReadRow>)> = Vec::new();
        loop {
            parser.step()?;
            if pending.is_none() && at_open(parser, "tbody") {
                bodies.push(section(parser, "tbody")?);
            } else if pending.is_some() || at_open(parser, "tr") {
                let mut rows: Vec<ReadRow> = pending.take().into_iter().collect();
                skip_blank(parser);
                while at_open(parser, "tr") {
                    rows.push(row(parser)?);
                    skip_blank(parser);
                }
                bodies.push((Attr::default(), rows));
                // Rows without an open `tbody` tag can end with its close tag.
                if matches!(parser.peek(), Some(CompactTokenView::Close("tbody"))) {
                    parser.advance();
                }
            } else {
                break;
            }
            skip_blank(parser);
        }
        if foot.is_none() && at_open(parser, "tfoot") {
            foot = Some(section(parser, "tfoot")?);
            skip_blank(parser);
        }
        // A table needs its close tag.
        match parser.peek() {
            Some(CompactTokenView::Close("table")) => parser.advance(),
            _ => return Err(Stop::Fail),
        }
        build(
            attr,
            caption,
            &widths,
            head,
            bodies,
            foot.unwrap_or_default(),
            &mut parser.cell_budget,
        )
        .map_err(|err| match err {
            TableBuildError::Empty => Stop::Fail,
            TableBuildError::TooLarge => Stop::TooLarge,
        })
    })?;
    out.push(Block::Table(Box::new(table)));
    Ok(())
}

fn columns(parser: &mut Parser<'_>) -> Parse<Vec<Width>> {
    let mut widths = Vec::new();
    if at_open(parser, "colgroup") {
        while at_open(parser, "colgroup") {
            parser.step()?;
            parser.advance();
            loop {
                skip_blank(parser);
                if parser.ends("colgroup") {
                    break;
                }
                if !at_open(parser, "col") {
                    return Err(Stop::Fail);
                }
                column(parser, &mut widths);
            }
            skip_blank(parser);
        }
    } else {
        while at_open(parser, "col") {
            parser.step()?;
            column(parser, &mut widths);
            skip_blank(parser);
        }
    }
    Ok(widths)
}

fn column(parser: &mut Parser<'_>, widths: &mut Vec<Width>) {
    let clean = match parser.peek() {
        Some(CompactTokenView::Open(_, attr_range)) => parser.clean_attrs(attr_range),
        _ => CleanAttrs::new(),
    };
    parser.advance();
    if matches!(parser.peek(), Some(CompactTokenView::Close("col"))) {
        parser.advance();
    }
    widths.push(parse_col_width(
        attribute(&clean, "width"),
        attribute(&clean, "style"),
    ));
}

/// Reads `thead`, `tbody` or `tfoot`: the attributes and the rows.
fn section(parser: &mut Parser<'_>, tag: &str) -> Parse<(Attr, Vec<ReadRow>)> {
    let attr = open_attr(parser);
    let mut rows = section_rows(parser, tag)?;
    let last_cell_is_implicit = rows
        .last()
        .and_then(|(_, cells)| cells.last())
        .is_some_and(|cell| !cell.explicitly_closed);
    if last_cell_is_implicit
        && rows.iter().enumerate().any(|(index, (_, cells))| {
            cells.iter().any(|cell| {
                u64::try_from(cell.cell.row_span).unwrap_or(0) > (rows.len() - index) as u64
            })
        })
    {
        // If the last cell has no close tag, a span past the section
        // makes Pandoc keep all later rows in the same section.
        loop {
            parser.step()?;
            skip_blank(parser);
            match parser.peek() {
                Some(CompactTokenView::Open(name @ ("tbody" | "tfoot"), _)) => {
                    rows.extend(section_rows(parser, name)?);
                }
                Some(CompactTokenView::Open("tr", _)) => rows.push(row(parser)?),
                _ => break,
            }
        }
    }
    Ok((attr, rows))
}

fn section_rows(parser: &mut Parser<'_>, tag: &str) -> Parse<Vec<ReadRow>> {
    parser.nested(|parser| {
        parser.advance();
        let mut rows = Vec::new();
        loop {
            parser.step()?;
            skip_blank(parser);
            if parser.ends(tag) {
                break;
            }
            if !at_open(parser, "tr") {
                return Err(Stop::Fail);
            }
            rows.push(row(parser)?);
        }
        Ok(rows)
    })
}

fn row(parser: &mut Parser<'_>) -> Parse<ReadRow> {
    let attr = open_attr(parser);
    let cells = parser.nested(|parser| {
        parser.advance();
        let mut cells = Vec::new();
        loop {
            parser.step()?;
            skip_blank(parser);
            if parser.ends("tr") {
                break;
            }
            match parser.peek() {
                Some(CompactTokenView::Open(name @ ("td" | "th"), attr_range)) => {
                    let clean = parser.clean_attrs(attr_range);
                    let content = parser.blocks_in(name)?;
                    let attr = to_attr_excluding(&clean, &["align", "rowspan", "colspan"]);
                    cells.push(ReadCell {
                        is_header: name == "th",
                        explicitly_closed: parser.previous_is_close("td")
                            || parser.previous_is_close("th"),
                        cell: build_cell(&clean, attr, content),
                    });
                }
                _ => return Err(Stop::Fail),
            }
        }
        Ok(cells)
    })?;
    Ok((attr, cells))
}
