use super::*;

/// The marker for the second display column of a wide character in the grid.
const WIDE_FILL: char = '\0';

/// The characters of a grid table, one entry for each display column.
pub(super) struct Grid {
    /// The lines of the table, with the table indentation removed.
    pub(super) rows: Vec<Vec<char>>,
    zero_width: Vec<Vec<(usize, char)>>,
    /// For each line, true when `=` and `:` count as `-` in the line: the top line and each `=` separator line.
    rules: Vec<bool>,
    /// For each display column, the sorted lines where the column holds a character other than `|`.
    marks: Vec<Vec<usize>>,
    /// For each display column, the sorted lines where the column holds `|` or `+`.
    verticals: Vec<Vec<usize>>,
    /// For each line, the sorted display columns that hold neither `+` nor a horizontal border character.
    breaks: Vec<Vec<usize>>,
    /// The display column of the right border of the table: the last `+` of
    /// the widest border line, without trailing spaces.
    outer: usize,
    /// The display column where the cells of the last column end. It is
    /// `outer`, but when a text line ends with `|` after `outer` and has no
    /// `|` at `outer` (wide characters), it is the last `|` of the widest
    /// text line, for all lines.
    edge: usize,
}

/// A traced cell: its bottom line and right column, and the row and column borders that the trace found.
struct Trace {
    /// The line of the bottom border.
    bottom: usize,
    /// The display column of the right border.
    right: usize,
    /// The lines where a `+` is on the left or the right border of the cell.
    row_borders: Vec<usize>,
    /// The display columns where a `+` is on the top or the bottom border of the cell.
    col_borders: Vec<usize>,
}

impl Grid {
    /// Builds the grid and its indexes from the lines of display columns.
    pub(super) fn new(texts: &[String], rules: Vec<bool>) -> Grid {
        let (rows, zero_width): (Vec<_>, Vec<_>) = texts
            .iter()
            .map(|text| {
                let mut columns = Vec::new();
                let mut zero_width = Vec::new();
                for c in text.chars() {
                    let width = char_width(c);
                    if width == 0 {
                        zero_width.push((columns.len(), c));
                    } else {
                        columns.push(c);
                        columns.extend(std::iter::repeat_n(WIDE_FILL, width - 1));
                    }
                }
                (columns, zero_width)
            })
            .unzip();
        let outer = rows
            .iter()
            .filter(|row| row.first() == Some(&'+'))
            .map(|row| row.iter().rposition(|c| *c != ' ').unwrap_or(0))
            .max()
            .unwrap_or(0);
        // Oracle probes: one shifted line moves the edge of all lines to the
        // last `|` of the widest text line.
        let edge = if rows.iter().any(|row| shifted_last_border(outer, row)) {
            rows.iter()
                .filter(|row| row.first() == Some(&'|') && row.last() == Some(&'|'))
                .map(|row| row.len() - 1)
                .fold(outer, usize::max)
        } else {
            outer
        };
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut grid = Grid {
            rows,
            zero_width,
            rules,
            marks: vec![Vec::new(); width],
            verticals: vec![Vec::new(); width],
            breaks: Vec::new(),
            outer,
            edge,
        };
        for (y, row) in grid.rows.iter().enumerate() {
            let mut breaks = Vec::new();
            for (x, c) in row.iter().enumerate() {
                crate::step(1);
                if *c != '|'
                    && !(x == outer && shifted_last_border(outer, row))
                    && let Some(list) = grid.marks.get_mut(x)
                {
                    list.push(y);
                }
                if matches!(c, '|' | '+')
                    && let Some(list) = grid.verticals.get_mut(x)
                {
                    list.push(y);
                }
                if *c != '+' && !grid.is_horizontal(y, x) {
                    breaks.push(x);
                }
            }
            grid.breaks.push(breaks);
        }
        grid
    }

    /// Returns the character at a line and a display column, or None past the end of the line.
    fn at(&self, y: usize, x: usize) -> Option<char> {
        self.rows.get(y).and_then(|row| row.get(x)).copied()
    }

    /// Returns true when the position is a `-` of a horizontal border.
    fn is_horizontal(&self, y: usize, x: usize) -> bool {
        match self.at(y, x) {
            Some('-') => true,
            Some('=' | ':') => self.rules.get(y).copied().unwrap_or(false),
            _ => false,
        }
    }

    /// Traces the cell with the top-left corner at (`top`, `left`): right along the top border, down the right border, left along the bottom border and up the left border.
    fn scan_cell(&self, top: usize, left: usize) -> Option<Trace> {
        // Every cell needs a left border on the next line: a `|` or the `+`
        // of its bottom border. This rejects each corner of the last border
        // line, and each corner above a broken row, without a walk along the line.
        if self.at(top, left) != Some('+') || !matches!(self.at(top + 1, left), Some('|' | '+')) {
            return None;
        }
        let width = self.rows.get(top).map_or(0, Vec::len);
        let mut col_borders = Vec::new();
        for right in left + 1..width {
            crate::step(1);
            if self.at(top, right) == Some('+') {
                col_borders.push(right);
                if let Some(mut trace) = self.scan_down(top, left, right) {
                    trace.col_borders.extend(col_borders);
                    return Some(trace);
                }
            } else if !self.is_horizontal(top, right) {
                return None;
            }
        }
        None
    }

    /// Follows the right border down from a corner until a bottom border closes the cell. A position past the end of the line counts as a vertical border.
    fn scan_down(&self, top: usize, left: usize, right: usize) -> Option<Trace> {
        let marks = self.marks.get(right)?;
        let first = marks.partition_point(|y| *y <= top);
        let mut row_borders = Vec::new();
        for &bottom in marks.get(first..)? {
            crate::step(1);
            if self.at(bottom, right) != Some('+') {
                return None;
            }
            row_borders.push(bottom);
            if let Some((col_borders, left_rows)) = self.scan_left(top, left, bottom, right) {
                row_borders.extend(left_rows);
                return Some(Trace {
                    bottom,
                    right,
                    row_borders,
                    col_borders,
                });
            }
        }
        None
    }

    /// Checks the bottom border and the left border of a cell. Returns the column borders of the bottom border and the row borders of the left border.
    fn scan_left(
        &self,
        top: usize,
        left: usize,
        bottom: usize,
        right: usize,
    ) -> Option<(Vec<usize>, Vec<usize>)> {
        crate::step(1);
        if self.at(bottom, left) != Some('+') || self.row_len(bottom) < right {
            return None;
        }
        let breaks = self.breaks.get(bottom)?;
        if breaks
            .get(breaks.partition_point(|x| *x <= left))
            .is_some_and(|x| *x < right)
        {
            return None;
        }
        let verticals = self.verticals.get(left)?;
        let from = verticals.partition_point(|y| *y <= top);
        let to = verticals.partition_point(|y| *y < bottom);
        if to.saturating_sub(from) != bottom.saturating_sub(top + 1) {
            return None;
        }
        let col_borders = (left + 1..right)
            .filter(|x| {
                crate::step(1);
                self.at(bottom, *x) == Some('+')
            })
            .collect();
        let row_borders = verticals
            .get(from..to)?
            .iter()
            .copied()
            .filter(|y| {
                crate::step(1);
                self.at(*y, left) == Some('+')
            })
            .collect();
        Some((col_borders, row_borders))
    }

    fn row_len(&self, y: usize) -> usize {
        self.rows.get(y).map_or(0, Vec::len)
    }

    /// Returns the text inside a cell, one line for each grid line, without trailing spaces.
    fn cell_text(&self, cell: &GridCell) -> String {
        let lines: Vec<String> = (cell.top + 1..cell.bottom)
            .map(|y| {
                let row = self.rows.get(y).map_or(&[][..], Vec::as_slice);
                let right = if cell.right == self.outer {
                    self.edge
                } else {
                    cell.right
                };
                let start = cell.left + 1;
                let end = right.min(row.len());
                let inside = row.get(start..end).unwrap_or(&[]);
                crate::step(inside.len() + 1);
                let zero_width = self.zero_width.get(y).map_or(&[][..], Vec::as_slice);
                let before = zero_width.partition_point(|&(column, _)| column < start);
                let mut zero_width = zero_width.iter().skip(before).peekable();
                let mut text = String::new();
                for (column, &c) in (start..).zip(inside) {
                    while let Some(&&(at, c)) = zero_width.peek()
                        && at == column
                    {
                        text.push(c);
                        zero_width.next();
                    }
                    if c != WIDE_FILL {
                        text.push(c);
                    }
                }
                for &(_, c) in zero_width.take_while(|&&(column, _)| column <= end) {
                    text.push(c);
                }
                text.trim_end_matches(SPACE).to_string()
            })
            .collect();
        let all_indented = lines
            .iter()
            .all(|line| line.is_empty() || line.starts_with(' '));
        let lines: Vec<&str> = lines
            .iter()
            .map(|line| {
                if all_indented {
                    line.strip_prefix(' ').unwrap_or(line)
                } else {
                    line
                }
            })
            .collect();
        lines.join("\n")
    }
}

/// Tells whether a text line has its right border after the right border
/// `outer` of the table and no `|` at `outer`.
fn shifted_last_border(outer: usize, row: &[char]) -> bool {
    row.len() > outer + 1
        && row.get(outer) != Some(&'|')
        && row.last() == Some(&'|')
        && row.first() == Some(&'|')
}

/// The corners of one grid table cell, as line indexes and display columns.
struct GridCell {
    /// The line of the top border.
    top: usize,
    /// The display column of the left border.
    left: usize,
    /// The line of the bottom border.
    bottom: usize,
    /// The display column of the right border.
    right: usize,
}

/// Returns true when the text (without the indentation) is a grid border line such as `+---+===+`.
fn is_grid_border(text: &str) -> bool {
    let text = text.trim_end_matches(SPACE);
    text.len() > 1
        && text.starts_with('+')
        && text.ends_with('+')
        && text.chars().all(|c| matches!(c, '+' | '-' | '=' | ':'))
        && text.chars().any(|c| matches!(c, '-' | '='))
}

/// Returns true when the text is a border line of `fill` characters with optional alignment colons at the segment ends, such as `+:---+---:+` for `-`.
fn is_rule_line(text: &str, fill: char) -> bool {
    let Some(inner) = text.trim_end_matches(SPACE).strip_prefix('+') else {
        return false;
    };
    let Some(segments) = inner.strip_suffix('+') else {
        return false;
    };
    segments.split('+').all(|segment| {
        let segment = segment.strip_prefix(':').unwrap_or(segment);
        let segment = segment.strip_suffix(':').unwrap_or(segment);
        !segment.is_empty() && segment.chars().all(|c| c == fill)
    })
}

/// Parses a grid table.
pub(super) fn grid_table<L: AsRef<str>>(
    lines: &[L],
    options: &TableOptions,
    parser: &mut dyn CellParser,
) -> Option<(Parts, usize)> {
    let first = lines.first()?.as_ref();
    let margin = indent(first);
    if margin > 3 {
        return None;
    }
    let strip = |line: &str| -> Option<String> {
        if indent(line) < margin {
            return None;
        }
        let text: String = line.chars().skip(margin).collect();
        (text.starts_with('+') || text.starts_with('|')).then_some(text)
    };
    let top_line = strip(first)?;
    if !is_rule_line(&top_line, '-') {
        return None;
    }
    let texts: Vec<String> = lines
        .iter()
        .map_while(|line| strip(line.as_ref()))
        .collect();
    let last_border = texts.iter().rposition(|text| is_grid_border(text))?;
    if last_border == 0 {
        return None;
    }
    let texts = texts.get(..=last_border)?;
    let grid = Grid::new(
        texts,
        texts
            .iter()
            .enumerate()
            .map(|(y, text)| y == 0 || is_rule_line(text, '='))
            .collect(),
    );
    let (cells, ys, xs) = grid_cells(&grid, parser)?;
    if cells.is_empty() {
        return None;
    }
    let position = |list: &[usize], value: usize| list.binary_search(&value).unwrap_or(0);

    // The parts come from the `=` borders: the first one ends the head, and the two last ones enclose the foot.
    let separators: Vec<usize> = texts
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, text)| is_rule_line(text, '='))
        .map(|(y, _)| y)
        .collect();
    let head_end = separators.first().copied();
    let foot_start = match separators.as_slice() {
        [.., before, last] if *last == last_border => Some(*before),
        _ => None,
    };

    let alignment_line = head_end
        .and_then(|y| grid.rows.get(y))
        .or(grid.rows.first());
    let alignment_line = alignment_line.map_or(&[][..], Vec::as_slice);
    let mut col_specs = grid_col_specs(&xs, alignment_line, options);
    // Oracle probes: a moved edge (wide characters) changes all widths.
    if let [.., right] = xs.as_slice()
        && *right == grid.outer
        && grid.edge > grid.outer
    {
        let mut shifted = xs.clone();
        if let Some(last) = shifted.last_mut() {
            *last = grid.edge;
        }
        col_specs = grid_col_specs(&shifted, alignment_line, options);
        if let Some(last) = col_specs.last_mut() {
            last.align = Alignment::AlignDefault;
        }
    }

    let mut built: Vec<(usize, usize, Cell)> = cells
        .iter()
        .map(|cell| {
            let text = grid.cell_text(cell);
            let content = if is_blank(&text) {
                Vec::new()
            } else {
                parser.blocks(&text)
            };
            let row = position(&ys, cell.top);
            let left = position(&xs, cell.left);
            let built = Cell {
                row_span: span(position(&ys, cell.bottom), row),
                col_span: span(position(&xs, cell.right), left),
                content,
                ..Cell::default()
            };
            (row, left, built)
        })
        .collect();
    // Pandoc fills each grid position that no cell covers with an empty
    // cell. Each row keeps the column ranges of its cells, so that a large
    // cell costs one range for each row and not one mark for each position.
    let width = xs.len().saturating_sub(1);
    let mut ranges: Vec<Vec<(usize, usize)>> = vec![Vec::new(); ys.len().saturating_sub(1)];
    for (row, left, cell) in &built {
        let rows = usize::try_from(cell.row_span).unwrap_or(1);
        let cols = usize::try_from(cell.col_span).unwrap_or(1);
        for list in ranges.iter_mut().skip(*row).take(rows) {
            crate::step(1);
            list.push((*left, left + cols));
        }
    }
    for (y, list) in ranges.iter_mut().enumerate() {
        list.sort_unstable();
        let mut x = 0;
        for &(start, end) in list.iter().chain(std::iter::once(&(width, width))) {
            while x < start.min(width) {
                crate::step(1);
                built.push((y, x, Cell::default()));
                x += 1;
            }
            x = x.max(end);
        }
    }
    built.sort_by_key(|(row, left, _)| (*row, *left));
    // Pandoc keeps paragraphs only when some cell has more than a single paragraph.
    let single_paragraphs = built.iter().all(|(_, _, cell)| {
        matches!(
            cell.content.as_slice(),
            [] | [Block::Para(_)] | [Block::Plain(_)]
        )
    });
    if single_paragraphs {
        for (_, _, cell) in &mut built {
            for block in &mut cell.content {
                if let Block::Para(inlines) = block {
                    *block = Block::Plain(std::mem::take(inlines));
                }
            }
        }
    }
    let mut rows: Vec<Row> = (0..ys.len().saturating_sub(1))
        .map(|_| Row::default())
        .collect();
    for (row, _, cell) in built {
        if let Some(target) = rows.get_mut(row) {
            target.cells.push(cell);
        }
    }

    let mut head = Vec::new();
    let mut body = Vec::new();
    let mut foot = Vec::new();
    for (index, row) in rows.into_iter().enumerate() {
        let top = ys.get(index).copied().unwrap_or(0);
        if head_end.is_some_and(|end| top < end) {
            head.push(row);
        } else if foot_start.is_some_and(|start| top >= start) {
            foot.push(row);
        } else {
            body.push(row);
        }
    }
    let parts = Parts {
        col_specs,
        head,
        body,
        foot,
    };
    Some((parts, last_border + 1))
}

/// Returns the number of boundaries between two boundary indexes, at least 1.
pub(super) fn span(end: usize, start: usize) -> i64 {
    i64::try_from(end.saturating_sub(start).max(1)).unwrap_or(1)
}

/// Finds all cells of a grid, sorted by top line and then by left column.
/// Also returns the sorted row border lines and column border columns. These come from each `+` on a traced cell border, also where no cell starts or ends.
/// Returns None when the parser deadline or an abort condition trips during the scan.
fn grid_cells(
    grid: &Grid,
    parser: &mut dyn CellParser,
) -> Option<(Vec<GridCell>, Vec<usize>, Vec<usize>)> {
    let mut corners: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut row_borders: BTreeSet<usize> = BTreeSet::from([0]);
    let mut col_borders: BTreeSet<usize> = BTreeSet::from([0]);
    // For each display column, the line above which cells already cover the column.
    let mut done: Vec<usize> = vec![0; grid.marks.len() + 1];
    // The corners where a scan found no cell. A later cell can add the same corner again.
    let mut failed: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut cells = Vec::new();
    corners.insert((0, 0));
    while let Some((top, left)) = corners.pop_first() {
        if !parser.can_read() {
            return None;
        }
        if done.get(left).is_none_or(|covered| top < *covered) || failed.contains(&(top, left)) {
            continue;
        }
        let Some(trace) = grid.scan_cell(top, left) else {
            failed.insert((top, left));
            continue;
        };
        row_borders.extend(trace.row_borders);
        col_borders.extend(trace.col_borders);
        for covered in done.iter_mut().take(trace.right).skip(left) {
            *covered = trace.bottom;
        }
        corners.insert((top, trace.right));
        corners.insert((trace.bottom, left));
        cells.push(GridCell {
            top,
            left,
            bottom: trace.bottom,
            right: trace.right,
        });
    }
    cells.sort_by_key(|cell| (cell.top, cell.left));
    Some((
        cells,
        row_borders.into_iter().collect(),
        col_borders.into_iter().collect(),
    ))
}

/// Builds the column specifications of a grid table from the column borders and the alignment line.
fn grid_col_specs(xs: &[usize], alignment_line: &[char], options: &TableOptions) -> Vec<ColSpec> {
    let total = xs
        .last()
        .copied()
        .unwrap_or(0)
        .saturating_sub(xs.first().copied().unwrap_or(0));
    // Oracle probes: the divisor is the table width plus the number of
    // columns, less 2 (one column of 90 dashes is 91/90 wide).
    let n = xs.len().saturating_sub(1);
    let quotient = options.columns.max((total + n).saturating_sub(2)).max(1) as f64;
    xs.windows(2)
        .map(|pair| {
            let (left, right) = match pair {
                [left, right] => (*left, *right),
                _ => (0, 0),
            };
            let left_colon = alignment_line.get(left + 1) == Some(&':');
            let right_colon = right > 0 && alignment_line.get(right - 1) == Some(&':');
            let align = match (left_colon, right_colon) {
                (true, true) => Alignment::AlignCenter,
                (true, false) => Alignment::AlignLeft,
                (false, true) => Alignment::AlignRight,
                (false, false) => Alignment::AlignDefault,
            };
            ColSpec {
                align,
                width: ColWidth::ColWidth((right - left) as f64 / quotient),
            }
        })
        .collect()
}
