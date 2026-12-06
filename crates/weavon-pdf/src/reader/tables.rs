//! Merged-cell table recovery for untagged PDF pages.
//!
//! Recovers both ruled grid tables (from horizontal and vertical vector rules
//! and rectangles) and whitespace-aligned multi-column tables with `col_span`
//! and `row_span` populated on Pandoc [`Cell`] values.

use weavon_ast::SortCold as _;
use weavon_ast::{
    Attr, Block, Caption, Cell, ColSpec, Row, Table, TableBody, TableFoot, TableHead,
};
use weavon_core::Context;

use crate::PdfResult as Result;

use super::content::{PageRule, TextRun};
use super::footnotes::is_caption_text;
use super::layout::{Line, lines_of_refs, runs_bbox};
use super::text::{Ignore, assemble_with_scripts};

/// Maximum merged rules considered for ruled-grid component clustering.
const MAX_CLUSTER_RULES: usize = 512;

/// Maximum grid cells constructed for a single ruled table.
const MAX_RULED_TABLE_CELLS: usize = 4096;

/// A recovered table together with its bounding box in PDF user space.
pub(crate) struct RecoveredTable {
    /// The Pandoc `Block::Table`.
    pub(crate) block: Block,
    /// Bounding box `[x0, y0, x1, y1]` (y increases upward).
    pub(crate) bbox: [f64; 4],
}

/// The result of scanning whitespace-aligned lines for a table.
pub(crate) enum TableScan {
    /// A table and the number of lines it consumed.
    Table(Block, usize),
    /// No table starts at the line.
    None,
    /// The lines up to this index form a table exceeding the cell budget.
    Refused(usize),
}

/// Compact flat 2D boolean grid without nested `Vec` allocations or panicking indexing.
struct BoolGrid {
    cols: usize,
    data: Vec<bool>,
}

impl BoolGrid {
    fn new(rows: usize, cols: usize) -> Self {
        Self {
            cols,
            data: vec![false; rows.saturating_mul(cols)],
        }
    }

    #[inline(never)]
    fn get(&self, r: usize, c: usize) -> bool {
        self.data.get(r * self.cols + c).copied().unwrap_or(false)
    }

    #[inline(never)]
    fn set(&mut self, r: usize, c: usize, val: bool) {
        if let Some(slot) = self.data.get_mut(r * self.cols + c) {
            *slot = val;
        }
    }

    #[inline(never)]
    fn fill_rect(&mut self, r0: usize, c0: usize, rs: usize, cs: usize) {
        for r in r0..r0 + rs {
            let start = r * self.cols + c0;
            if let Some(slice) = self.data.get_mut(start..start + cs) {
                slice.fill(true);
            }
        }
    }
}

/// Disjoint-set union for small rule graphs.
struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(len: usize) -> Self {
        Self {
            parent: (0..len).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while let Some(&p) = self.parent.get(x)
            && p != x
        {
            let gp = self.parent.get(p).copied().unwrap_or(p);
            if let Some(slot) = self.parent.get_mut(x) {
                *slot = gp;
            }
            x = p;
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb
            && let Some(slot) = self.parent.get_mut(rb)
        {
            *slot = ra;
        }
    }
}

/// Merges collinear overlapping or nearly touching rules along the same axis.
fn merge_rules(mut rules: Vec<PageRule>, horizontal: bool) -> Vec<PageRule> {
    const AXIS_TOL: f64 = 2.5;
    const GAP_TOL: f64 = 2.5;
    if rules.is_empty() {
        return rules;
    }
    let axis = |r: &PageRule| {
        if horizontal {
            (r.y0, r.y1)
        } else {
            (r.x0, r.x1)
        }
    };
    let span = |r: &PageRule| {
        if horizontal {
            (r.x0, r.x1)
        } else {
            (r.y0, r.y1)
        }
    };
    let make = |a: f64, s0: f64, s1: f64| {
        if horizontal {
            PageRule {
                x0: s0,
                y0: a,
                x1: s1,
                y1: a,
                horizontal: true,
            }
        } else {
            PageRule {
                x0: a,
                y0: s0,
                x1: a,
                y1: s1,
                horizontal: false,
            }
        }
    };
    rules.sort_cold_by(|a, b| {
        axis(a)
            .0
            .total_cmp(&axis(b).0)
            .then(span(a).0.total_cmp(&span(b).0))
    });
    let mut clusters: Vec<Vec<PageRule>> = Vec::new();
    for rule in rules {
        let key = axis(&rule).0;
        if let Some(last) = clusters.last_mut()
            && let Some(first) = last.first()
            && (key - axis(first).0).abs() <= AXIS_TOL
        {
            last.push(rule);
            continue;
        }
        clusters.push(vec![rule]);
    }
    let mut merged = Vec::new();
    for mut cluster in clusters {
        cluster.sort_cold_by(|a, b| span(a).0.total_cmp(&span(b).0));
        let avg = cluster
            .iter()
            .map(|r| {
                let (a0, a1) = axis(r);
                (a0 + a1) * 0.5
            })
            .sum::<f64>()
            / (cluster.len() as f64);
        let mut cur: Option<(f64, f64)> = None;
        for r in cluster {
            let (s0, s1) = span(&r);
            match cur {
                Some((c0, c1)) if s0 <= c1 + GAP_TOL => cur = Some((c0, c1.max(s1))),
                Some((c0, c1)) => {
                    merged.push(make(avg, c0, c1));
                    cur = Some((s0, s1));
                }
                None => cur = Some((s0, s1)),
            }
        }
        if let Some((c0, c1)) = cur {
            merged.push(make(avg, c0, c1));
        }
    }
    merged
}

/// Clusters sorted coordinates within `tol` and returns cluster averages.
fn cluster_coords(mut coords: Vec<f64>, tol: f64, descending: bool) -> Vec<f64> {
    coords.sort_cold_by(f64::total_cmp);
    let Some(&first) = coords.first() else {
        return coords;
    };
    let mut out = Vec::new();
    let mut sum = first;
    let mut count = 1usize;
    let mut anchor = first;
    for &c in coords.iter().skip(1) {
        if (c - anchor).abs() <= tol {
            sum += c;
            count += 1;
        } else {
            out.push(sum / (count as f64));
            sum = c;
            count = 1;
            anchor = c;
        }
    }
    out.push(sum / (count as f64));
    if descending {
        out.reverse();
    }
    out
}

/// Returns the overlap fraction of interval `[a0, a1]` with `[b0, b1]` relative
/// to the length of `[b0, b1]`.
fn overlap_fraction(a0: f64, a1: f64, b0: f64, b1: f64) -> f64 {
    let len = (b1 - b0).abs();
    if len <= 1e-6 {
        return 0.0;
    }
    let lo = a0.min(a1).max(b0.min(b1));
    let hi = a0.max(a1).min(b0.max(b1));
    ((hi - lo).max(0.0)) / len
}

/// A connected component of intersecting horizontal and vertical rules forming
/// a candidate ruled table grid (`num_rows >= 2`, `num_cols >= 2`).
struct RuledGrid {
    ch: Vec<PageRule>,
    cv: Vec<PageRule>,
    xs: Vec<f64>,
    ys: Vec<f64>,
    bbox: [f64; 4],
}

/// Clusters intersecting horizontal and vertical rules (optionally clipped to
/// `clip_bbox`) into candidate ruled table grids.
fn detect_ruled_grids(
    rules: &[PageRule],
    clip_bbox: Option<[f64; 4]>,
    body: f64,
    context: &Context,
) -> Result<Vec<RuledGrid>> {
    if rules.is_empty() {
        return Ok(Vec::new());
    }
    let pad = body.max(8.0) * 1.5;
    let mut h_raw = Vec::new();
    let mut v_raw = Vec::new();
    for &r in rules {
        if let Some(bbox) = clip_bbox
            && (r.x1 < bbox[0] - pad
                || r.x0 > bbox[2] + pad
                || r.y1 < bbox[1] - pad
                || r.y0 > bbox[3] + pad)
        {
            continue;
        }
        if r.horizontal {
            h_raw.push(r);
        } else {
            v_raw.push(r);
        }
    }
    if h_raw.is_empty() || v_raw.is_empty() {
        return Ok(Vec::new());
    }
    let h_rules = merge_rules(h_raw, true);
    let v_rules = merge_rules(v_raw, false);
    if h_rules.len() + v_rules.len() > MAX_CLUSTER_RULES || h_rules.len() < 2 {
        return Ok(Vec::new());
    }

    let h_len = h_rules.len();
    let total = h_len + v_rules.len();
    let mut uf = UnionFind::new(total);
    let tol = 3.5;
    for (hi, h) in h_rules.iter().enumerate() {
        if hi.is_multiple_of(64) {
            context.check_deadline()?;
        }
        for (vi, v) in v_rules.iter().enumerate() {
            if v.x0 >= h.x0 - tol && v.x0 <= h.x1 + tol && h.y0 >= v.y0 - tol && h.y0 <= v.y1 + tol
            {
                uf.union(hi, h_len + vi);
            }
        }
    }

    let mut comp_h: Vec<Vec<PageRule>> = vec![Vec::new(); total];
    let mut comp_v: Vec<Vec<PageRule>> = vec![Vec::new(); total];
    for (hi, &h) in h_rules.iter().enumerate() {
        if let Some(slot) = comp_h.get_mut(uf.find(hi)) {
            slot.push(h);
        }
    }
    for (vi, &v) in v_rules.iter().enumerate() {
        if let Some(slot) = comp_v.get_mut(uf.find(h_len + vi)) {
            slot.push(v);
        }
    }

    let mut grids = Vec::new();
    for (ch, cv) in comp_h.into_iter().zip(comp_v) {
        if ch.len() < 2 || cv.is_empty() {
            continue;
        }
        let ys = cluster_coords(ch.iter().map(|r| r.y0).collect(), 2.5, true);
        let mut xs = cluster_coords(cv.iter().map(|r| r.x0).collect(), 2.5, false);
        let min_hx = ch.iter().map(|r| r.x0).fold(f64::INFINITY, f64::min);
        let max_hx = ch.iter().map(|r| r.x1).fold(f64::NEG_INFINITY, f64::max);
        if let Some(&first_x) = xs.first()
            && min_hx + 1.5 * body < first_x
        {
            xs.insert(0, min_hx);
        }
        if let Some(&last_x) = xs.last()
            && max_hx - 1.5 * body > last_x
        {
            xs.push(max_hx);
        }
        if ys.len() < 3 || xs.len() < 3 {
            continue;
        }
        let Some(&table_x0) = xs.first() else {
            continue;
        };
        let Some(&table_x1) = xs.last() else {
            continue;
        };
        let Some(&table_y1) = ys.first() else {
            continue;
        };
        let Some(&table_y0) = ys.last() else {
            continue;
        };
        grids.push(RuledGrid {
            ch,
            cv,
            xs,
            ys,
            bbox: [table_x0, table_y0, table_x1, table_y1],
        });
    }
    Ok(grids)
}

/// Returns bounding boxes `[x0, y0, x1, y1]` of connected ruled-table grids
/// on a page so XY-cut segmentation keeps ruled tables intact instead of
/// splitting them into prose columns.
pub(crate) fn ruled_table_bboxes(
    rules: &[PageRule],
    body: f64,
    context: &Context,
) -> Result<Vec<[f64; 4]>> {
    let grids = detect_ruled_grids(rules, None, body, context)?;
    Ok(grids.into_iter().map(|g| g.bbox).collect())
}

/// Verifies that every section and row of `table` satisfies the Pandoc grid
/// occupancy invariant: `sum(col_span) + carried_row_spans == col_specs.len()`,
/// with no overlapping spans and no `row_span` extending past its section end.
#[allow(dead_code)]
pub(crate) fn verify_table_grid_invariant(table: &Table) -> bool {
    let ncols = table.col_specs.len();
    let check_section = |rows: &[Row]| -> bool {
        let mut carried = vec![0usize; ncols];
        for row in rows {
            let carried_count = carried.iter().filter(|&&rem| rem > 0).count();
            let mut emitted_cols = 0usize;
            let mut col = 0usize;
            for cell in &row.cells {
                if cell.col_span < 1 || cell.row_span < 1 {
                    return false;
                }
                let cs = cell.col_span as usize;
                let rs = cell.row_span as usize;
                while col < ncols && carried[col] > 0 {
                    col += 1;
                }
                if col + cs > ncols {
                    return false;
                }
                if carried[col..col + cs].iter().any(|&rem| rem > 0) {
                    return false;
                }
                for slot in &mut carried[col..col + cs] {
                    *slot = rs;
                }
                emitted_cols += cs;
                col += cs;
            }
            if carried_count + emitted_cols != ncols {
                return false;
            }
            for slot in &mut carried {
                *slot = slot.saturating_sub(1);
            }
        }
        carried.iter().all(|&rem| rem == 0)
    };
    if !check_section(&table.head.rows) {
        return false;
    }
    for body in &table.bodies {
        if !check_section(&body.head) || !check_section(&body.body) {
            return false;
        }
    }
    check_section(&table.foot.rows)
}

/// Extracts ruled grid tables (supporting `col_span` and `row_span`) from a
/// region's runs and overlapping vector rules. Returns the recovered tables
/// sorted top-to-bottom along with a boolean mask of consumed run indices.
pub(crate) fn extract_ruled_tables(
    runs: &[&TextRun],
    rules: &[PageRule],
    body: f64,
    cells_left: &mut usize,
    context: &Context,
) -> Result<(Vec<RecoveredTable>, Vec<bool>)> {
    let mut consumed = vec![false; runs.len()];
    if runs.is_empty() || rules.is_empty() || *cells_left < 4 {
        return Ok((Vec::new(), consumed));
    }
    let bbox = runs_bbox(runs);
    let grids = detect_ruled_grids(rules, Some(bbox), body, context)?;

    let mut tables = Vec::new();
    for RuledGrid {
        ch,
        cv,
        xs,
        ys,
        bbox: [table_x0, table_y0, table_x1, table_y1],
    } in grids
    {
        let num_rows = ys.len() - 1;
        let num_cols = xs.len() - 1;
        let Some(grid_area) = num_rows.checked_mul(num_cols) else {
            continue;
        };
        if grid_area > *cells_left || grid_area > MAX_RULED_TABLE_CELLS {
            continue;
        }

        let mut inside_runs: Vec<(usize, &TextRun)> = Vec::new();
        for (idx, (&run, &used)) in runs.iter().zip(&consumed).enumerate() {
            if used {
                continue;
            }
            let cx = (run.x + run.end_x) * 0.5;
            let cy = run.y + 0.35 * run.font_size;
            if cx >= table_x0 - 3.0
                && cx <= table_x1 + 3.0
                && cy >= table_y0 - 3.0
                && cy <= table_y1 + 3.0
            {
                inside_runs.push((idx, run));
            }
        }
        if inside_runs.len() < 2 {
            continue;
        }

        let coord = |v: &[f64], i: usize| v.get(i).copied().unwrap_or(0.0);
        // Compute internal wall matrices.
        let mut v_wall = BoolGrid::new(num_rows, num_cols);
        for r in 0..num_rows {
            let (y_top, y_bot) = (coord(&ys, r), coord(&ys, r + 1));
            for c in 1..num_cols {
                let x = coord(&xs, c);
                let has = cv.iter().any(|v| {
                    (v.x0 - x).abs() <= 3.0 && overlap_fraction(v.y0, v.y1, y_bot, y_top) >= 0.45
                });
                v_wall.set(r, c, has);
            }
        }
        let mut h_wall = BoolGrid::new(num_rows, num_cols);
        for r in 1..num_rows {
            let y = coord(&ys, r);
            for c in 0..num_cols {
                let (x_l, x_r) = (coord(&xs, c), coord(&xs, c + 1));
                let has = ch.iter().any(|h| {
                    (h.y0 - y).abs() <= 3.0 && overlap_fraction(h.x0, h.x1, x_l, x_r) >= 0.45
                });
                h_wall.set(r, c, has);
            }
        }

        // Partition the grid into rectangular merged cells.
        let mut visited = BoolGrid::new(num_rows, num_cols);
        let mut cell_specs: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); num_rows];
        for (r, row_specs) in cell_specs.iter_mut().enumerate() {
            for c in 0..num_cols {
                if visited.get(r, c) {
                    continue;
                }
                let mut col_span = 1usize;
                while c + col_span < num_cols
                    && !v_wall.get(r, c + col_span)
                    && !visited.get(r, c + col_span)
                {
                    col_span += 1;
                }
                let mut row_span = 1usize;
                while r + row_span < num_rows {
                    let next_r = r + row_span;
                    let open_top = (0..col_span)
                        .all(|dc| !h_wall.get(next_r, c + dc) && !visited.get(next_r, c + dc));
                    let no_inner_v = (1..col_span).all(|dc| !v_wall.get(next_r, c + dc));
                    let left_aligned = c == 0 || v_wall.get(next_r, c);
                    let right_aligned =
                        c + col_span == num_cols || v_wall.get(next_r, c + col_span);
                    if open_top && no_inner_v && left_aligned && right_aligned {
                        row_span += 1;
                    } else {
                        break;
                    }
                }
                visited.fill_rect(r, c, row_span, col_span);
                row_specs.push((c, row_span, col_span));
            }
        }

        // Assign each run inside the table to its containing merged cell.
        let mut cell_runs: Vec<Vec<Vec<&TextRun>>> = cell_specs
            .iter()
            .map(|row| vec![Vec::new(); row.len()])
            .collect();
        let mut matched_indices = Vec::new();
        for &(run_idx, run) in &inside_runs {
            let cx = (run.x + run.end_x) * 0.5;
            let cy = run.y + 0.35 * run.font_size;
            'search: for (r, (specs, runs_row)) in cell_specs.iter().zip(&mut cell_runs).enumerate()
            {
                for (&(c, rs, cs), cell_slot) in specs.iter().zip(runs_row.iter_mut()) {
                    if cx >= coord(&xs, c) - 3.0
                        && cx <= coord(&xs, c + cs) + 3.0
                        && cy >= coord(&ys, r + rs) - 3.0
                        && cy <= coord(&ys, r) + 3.0
                    {
                        cell_slot.push(run);
                        matched_indices.push(run_idx);
                        break 'search;
                    }
                }
            }
        }

        let populated_rows = cell_runs
            .iter()
            .filter(|row| row.iter().any(|runs| !runs.is_empty()))
            .count();
        if populated_rows < 2 {
            continue;
        }

        // Determine header row count without splitting any row_span across head/body.
        let row_is_bold = |r: usize| -> bool {
            let mut has_text = false;
            for runs in cell_runs.get(r).map(Vec::as_slice).unwrap_or(&[]) {
                for run in runs {
                    if !run.text.trim().is_empty() {
                        has_text = true;
                        if !run.bold {
                            return false;
                        }
                    }
                }
            }
            has_text
        };
        let all_bold = (0..num_rows).all(row_is_bold);
        let mut head_rows = 0usize;
        if !all_bold && row_is_bold(0) {
            head_rows = 1;
            while head_rows < num_rows && row_is_bold(head_rows) {
                head_rows += 1;
            }
        }
        // Extend head_rows if any header cell spans past the boundary.
        let mut extended = true;
        while extended && head_rows > 0 && head_rows < num_rows {
            extended = false;
            for (r, specs) in cell_specs.iter().enumerate().take(head_rows) {
                for &(_, rs, _) in specs {
                    if r + rs > head_rows {
                        head_rows = r + rs;
                        extended = true;
                    }
                }
            }
        }
        if head_rows >= num_rows {
            head_rows = 0;
        }

        let build_row = |r: usize, is_header: bool| -> Row {
            let specs = cell_specs.get(r).map(Vec::as_slice).unwrap_or(&[]);
            let runs_row = cell_runs.get(r).map(Vec::as_slice).unwrap_or(&[]);
            let cells = specs
                .iter()
                .zip(runs_row)
                .map(|(&(_, rs, cs), runs)| {
                    let content = assemble_cell_runs(runs, is_header);
                    Cell {
                        row_span: rs as i64,
                        col_span: cs as i64,
                        content,
                        ..Cell::default()
                    }
                })
                .collect();
            Row {
                attr: Attr::default(),
                cells,
            }
        };

        let head: Vec<Row> = (0..head_rows).map(|r| build_row(r, true)).collect();
        let body_rows: Vec<Row> = (head_rows..num_rows).map(|r| build_row(r, false)).collect();
        let total_cells = cell_specs
            .iter()
            .flat_map(|row| row.iter())
            .map(|&(_, rs, cs)| rs.saturating_mul(cs))
            .fold(0usize, usize::saturating_add);
        if total_cells > *cells_left {
            continue;
        }
        *cells_left -= total_cells;
        for idx in matched_indices {
            if let Some(slot) = consumed.get_mut(idx) {
                *slot = true;
            }
        }
        let table = Table {
            attr: Attr::default(),
            caption: Caption::default(),
            col_specs: vec![ColSpec::default(); num_cols],
            head: TableHead {
                attr: Attr::default(),
                rows: head,
            },
            bodies: vec![TableBody {
                body: body_rows,
                ..TableBody::default()
            }],
            foot: TableFoot::default(),
        };
        debug_assert!(
            verify_table_grid_invariant(&table),
            "ruled table violates Pandoc grid invariant"
        );
        tables.push(RecoveredTable {
            block: Block::Table(Box::new(table)),
            bbox: [table_x0, table_y0, table_x1, table_y1],
        });
    }

    tables.sort_cold_by(|a, b| b.bbox[3].total_cmp(&a.bbox[3]));
    Ok((tables, consumed))
}

/// Assembles text runs inside a table cell in visual reading order.
fn assemble_cell_runs(runs: &[&TextRun], is_header: bool) -> Vec<Block> {
    if runs.is_empty() {
        return Vec::new();
    }
    let lines = lines_of_refs(runs);
    let tagged: Vec<(&TextRun, bool)> = lines.iter().flat_map(Line::tagged_runs).collect();
    let plain_refs: Vec<&TextRun> = tagged.iter().map(|&(r, _)| r).collect();
    let ignore = if is_header {
        Ignore::uniform(&plain_refs)
    } else {
        Ignore::default()
    };
    let inlines = assemble_with_scripts(&tagged, ignore);
    if inlines.is_empty() {
        Vec::new()
    } else {
        vec![Block::Plain(inlines)]
    }
}

/// Maps a span `[sx0, sx1]` onto a contiguous range of column tracks
/// `(c_start, c_end)` (inclusive).
fn map_span_to_tracks(
    sx0: f64,
    sx1: f64,
    tracks: &[(f64, f64)],
    bounds: &[f64],
    size: f64,
) -> Option<(usize, usize)> {
    let (Some(&(t_first, _)), Some(&(_, t_last))) = (tracks.first(), tracks.last()) else {
        return None;
    };
    let k = tracks.len();
    let tol = 0.6 * size.max(1.0);
    if sx1 < t_first - 2.5 * size || sx0 > t_last + 2.5 * size {
        return None;
    }
    let mut c_start: Option<usize> = None;
    let mut c_end: Option<usize> = None;
    for (c, &(tx0, tx1)) in tracks.iter().enumerate() {
        let overlaps = sx0 <= tx1 + tol && sx1 >= tx0 - tol;
        if overlaps {
            c_start = Some(c_start.map_or(c, |s| s.min(c)));
            c_end = Some(c_end.map_or(c, |e| e.max(c)));
        }
    }
    // Check midpoint boundaries straddled by centered spanning headers.
    for (c, &mid) in bounds.iter().enumerate().take(k).skip(1) {
        if sx0 < mid - 1.0 && sx1 > mid + 1.0 {
            c_start = Some(c_start.map_or(c - 1, |s| s.min(c - 1)));
            c_end = Some(c_end.map_or(c, |e| e.max(c)));
        }
    }
    if let (Some(s), Some(e)) = (c_start, c_end) {
        return Some((s, e));
    }
    // Fallback: pick the track whose midpoint is closest to the span center.
    let center = (sx0 + sx1) * 0.5;
    let mut best = 0usize;
    let mut best_dist = f64::INFINITY;
    for (c, &(tx0, tx1)) in tracks.iter().enumerate() {
        let dist = ((tx0 + tx1) * 0.5 - center).abs();
        if dist < best_dist {
            best_dist = dist;
            best = c;
        }
    }
    Some((best, best))
}

/// Checks whether a horizontal rule separates `y_above` and `y_below` over the
/// horizontal range `[x0, x1]`.
fn has_h_rule_between(rules: &[PageRule], y_above: f64, y_below: f64, x0: f64, x1: f64) -> bool {
    let lo = y_below.min(y_above) - 2.0;
    let hi = y_below.max(y_above) + 2.0;
    rules.iter().any(|r| {
        r.horizontal && r.y0 >= lo && r.y0 <= hi && overlap_fraction(r.x0, r.x1, x0, x1) >= 0.45
    })
}

/// Scans lines starting at `start` for a whitespace-aligned table, supporting
/// `col_span` (spanning headers, centered headers, cmidrule groups) and
/// `row_span` (multi-row headers, vertically-centered labels, grouped first
/// column).
pub(crate) fn scan_whitespace_table(
    lines: &[Line<'_>],
    start: usize,
    body: f64,
    rules: &[PageRule],
    cells_left: &mut usize,
) -> TableScan {
    let Some(first) = lines.get(start) else {
        return TableScan::None;
    };
    if first.size >= 1.18 * body || is_caption_text(&first.text()) {
        return TableScan::None;
    }

    // Determine whether `start` is a multi-span line or a spanning header line
    // directly above a multi-span line.
    let anchor = if first.spans.len() >= 2 {
        start
    } else if first.spans.len() == 1
        && let Some(next) = lines.get(start + 1)
        && next.spans.len() >= 2
        && first.y - next.y <= 2.5 * first.size.max(next.size)
        && (first.bold()
            || has_h_rule_between(
                rules,
                first.y,
                next.y,
                first.span_start(0),
                first.span_end(0),
            ))
        && first.span_start(0) >= next.span_start(0) - 2.0 * body
        && first.span_end(0) <= next.span_end(next.spans.len() - 1) + 2.0 * body
    {
        start + 1
    } else {
        return TableScan::None;
    };

    // Inspect a bounded lookahead window from `anchor` to discover the column
    // tracks cleanly in O(1).
    let mut window_end = anchor + 1;
    let Some(lookahead) = lines.get(anchor..(anchor + 16).min(lines.len())) else {
        return TableScan::None;
    };
    for pair in lookahead.windows(2) {
        let [prev, line] = pair else {
            continue;
        };
        if prev.y - line.y > 2.5 * line.size.max(prev.size)
            || line.size >= 1.18 * body
            || is_caption_text(&line.text())
        {
            break;
        }
        window_end += 1;
    }

    let Some(window) = lines.get(anchor..window_end) else {
        return TableScan::None;
    };
    let max_spans = window.iter().map(|l| l.spans.len()).max().unwrap_or(0);
    if max_spans < 2 {
        return TableScan::None;
    }

    // Prefer the highest span count that appears on at least 2 aligned lines,
    // falling back to `lines[anchor].spans.len()`.
    let Some(anchor_line) = window.first() else {
        return TableScan::None;
    };
    let mut target_cols = anchor_line.spans.len();
    for cand in (2..=max_spans).rev() {
        let matching: Vec<&Line<'_>> = window.iter().filter(|l| l.spans.len() == cand).collect();
        if matching.len() >= 2 {
            target_cols = cand;
            break;
        }
    }

    // Build column tracks from lines in the window with `target_cols` spans.
    let template_lines: Vec<&Line<'_>> = window
        .iter()
        .filter(|l| l.spans.len() == target_cols)
        .collect();
    let Some(&seed) = template_lines.first() else {
        return TableScan::None;
    };
    let mut tracks: Vec<(f64, f64)> = (0..target_cols)
        .map(|c| (seed.span_start(c), seed.span_end(c)))
        .collect();
    for line in template_lines.iter().skip(1) {
        let aligned = tracks.iter().enumerate().all(|(c, &(left, right))| {
            let start_near = (line.span_start(c) - left).abs() <= 2.0 * line.size;
            let overlaps = line.span_start(c) < right && line.span_end(c) > left;
            start_near || overlaps
        });
        if aligned {
            for (c, track) in tracks.iter_mut().enumerate() {
                track.0 = track.0.min(line.span_start(c));
                track.1 = track.1.max(line.span_end(c));
            }
        }
    }
    // Verify tracks are strictly ordered and non-overlapping.
    if tracks
        .windows(2)
        .any(|pair| matches!(*pair, [a, b] if a.1 >= b.0))
    {
        // Fall back to seed spans if merged tracks overlapped.
        tracks = (0..target_cols)
            .map(|c| (seed.span_start(c), seed.span_end(c)))
            .collect();
    }
    if tracks
        .windows(2)
        .any(|pair| matches!(*pair, [a, b] if a.1 >= b.0))
    {
        return TableScan::None;
    }

    let k = tracks.len();
    let mut bounds = Vec::with_capacity(k + 1);
    let (Some(&(left, _)), Some(&(_, right))) = (tracks.first(), tracks.last()) else {
        return TableScan::None;
    };
    bounds.push(left);
    for pair in tracks.windows(2) {
        if let [(_, prev_right), (next_left, _)] = *pair {
            bounds.push((prev_right + next_left) * 0.5);
        }
    }
    bounds.push(right);

    type SpanPlacement = (usize, usize, usize);
    // Scan rows from `start` forward using track mapping.
    let mut mapped_rows: Vec<(usize, Vec<SpanPlacement>)> = Vec::new();
    let mut previous: Option<&Line<'_>> = None;
    for (line_index, line) in lines.iter().enumerate().skip(start) {
        if previous.is_some_and(|prev| {
            prev.y - line.y > 2.5 * line.size.max(prev.size)
                || line.size >= 1.18 * body
                || is_caption_text(&line.text())
        }) {
            break;
        }
        previous = Some(line);
        if line.spans.is_empty() || line.spans.len() > k {
            break;
        }
        // Check alignment of every span on this line.
        let mut placements: Vec<(usize, usize, usize)> = Vec::with_capacity(line.spans.len());
        let mut valid = true;
        let mut prev_end: Option<usize> = None;
        for span_idx in 0..line.spans.len() {
            let sx0 = line.span_start(span_idx);
            let sx1 = line.span_end(span_idx);
            let Some((c0, c1)) = map_span_to_tracks(sx0, sx1, &tracks, &bounds, line.size) else {
                valid = false;
                break;
            };
            // For lines with `k` spans, enforce the strict per-column alignment
            // test so non-table prose lines with coincidental gaps don't merge.
            if line.spans.len() == k {
                let Some(&(t0, t1)) = tracks.get(span_idx) else {
                    valid = false;
                    break;
                };
                let start_near = (sx0 - t0).abs() <= 2.0 * line.size;
                let overlaps = sx0 < t1 && sx1 > t0;
                if !(start_near || overlaps) || c0 != span_idx || c1 != span_idx {
                    valid = false;
                    break;
                }
            }
            if prev_end.is_some_and(|pe| c0 <= pe) {
                valid = false;
                break;
            }
            prev_end = Some(c1);
            placements.push((span_idx, c0, c1));
        }
        if !valid {
            break;
        }
        // A 1-span line after `anchor` is only allowed if it stays strictly
        // inside a single track (potential centered rowspan label) or is a
        // bold interior subheader.
        if line.spans.len() == 1
            && line_index > anchor
            && let Some(&(_, c0, c1)) = placements.first()
            && c0 != c1
            && !line.bold()
        {
            break;
        }
        mapped_rows.push((line_index, placements));
    }

    // Trim trailing 1-span lines so we never absorb body paragraphs after a table.
    while mapped_rows
        .last()
        .is_some_and(|&(line_idx, _)| lines.get(line_idx).is_some_and(|l| l.spans.len() == 1))
    {
        mapped_rows.pop();
    }
    let Some(&(last_line_idx, _)) = mapped_rows.last() else {
        return TableScan::None;
    };
    let count = last_line_idx + 1 - start;
    let multi_span_rows = mapped_rows
        .iter()
        .filter(|&&(line_idx, _)| lines.get(line_idx).is_some_and(|l| l.spans.len() >= 2))
        .count();
    if count < 2 || multi_span_rows < 2 {
        return TableScan::None;
    }
    let Some(budget_cells) = count.checked_mul(k) else {
        return TableScan::Refused(start + count);
    };
    if budget_cells > *cells_left {
        return TableScan::Refused(start + count);
    }

    // Build editable grid rows.
    #[derive(Clone)]
    struct GridCell<'r> {
        runs: Vec<(&'r TextRun, bool)>,
        col_span: usize,
        row_span: usize,
    }

    struct GridRow<'r> {
        y: f64,
        bold: bool,
        cells: Vec<Option<GridCell<'r>>>,
    }

    let mut grid_rows: Vec<GridRow<'_>> = Vec::with_capacity(mapped_rows.len());
    for &(line_idx, ref placements) in &mapped_rows {
        let Some(line) = lines.get(line_idx) else {
            continue;
        };
        let mut cells: Vec<Option<GridCell<'_>>> = vec![None; k];
        for &(span_idx, c0, mut c1) in placements {
            // Check cmidrule directly under this line that groups tracks starting at c0.
            let y = line.y;
            for r in rules {
                if r.horizontal
                    && r.y0 < y
                    && y - r.y0 <= 1.2 * line.size.max(body)
                    && let Some((rc0, rc1)) = map_span_to_tracks(r.x0, r.x1, &tracks, &bounds, body)
                    && rc0 <= c0
                    && rc1 >= c1
                    && rc1 > c1
                    && (c1 + 1..=rc1)
                        .all(|cc| placements.iter().all(|&(_, oc0, oc1)| cc < oc0 || cc > oc1))
                {
                    c1 = rc1;
                }
            }
            let tagged = line.tagged_span_runs(span_idx);
            if let Some(slot) = cells.get_mut(c0) {
                *slot = Some(GridCell {
                    runs: tagged,
                    col_span: c1 - c0 + 1,
                    row_span: 1,
                });
            }
        }
        grid_rows.push(GridRow {
            y: line.y,
            bold: line.bold(),
            cells,
        });
    }

    let row_slot_occupied = |row: &GridRow<'_>, col: usize| -> bool {
        row.cells.iter().enumerate().any(|(c, cell)| {
            cell.as_ref()
                .is_some_and(|cell| col >= c && col < c + cell.col_span)
        })
    };

    // Collapse vertically-centered single-cell rowspan lines into the row above,
    // respecting full col_span/row_span occupancy on both adjacent rows.
    let mut collapsed: Vec<GridRow<'_>> = Vec::with_capacity(grid_rows.len());
    let mut idx = 0usize;
    while idx < grid_rows.len() {
        let single_col_pos = if idx > 0
            && let Some(cur) = grid_rows.get(idx)
            && let Some(next_row) = grid_rows.get(idx + 1)
        {
            let mut found = None;
            let mut many = false;
            for (c, cell) in cur.cells.iter().enumerate() {
                if cell.is_some() {
                    if found.is_some() {
                        many = true;
                        break;
                    }
                    found = Some(c);
                }
            }
            if !many
                && let Some(c) = found
                && let Some(prev_idx) = collapsed.len().checked_sub(1)
            {
                let prev_occupied = collapsed.iter().enumerate().any(|(ri, row)| {
                    row.cells.iter().enumerate().any(|(cc, cell)| {
                        cell.as_ref().is_some_and(|cell| {
                            c >= cc && c < cc + cell.col_span && ri + cell.row_span > prev_idx
                        })
                    })
                });
                let next_occupied = row_slot_occupied(next_row, c);
                let single_col = cur
                    .cells
                    .get(c)
                    .and_then(Option::as_ref)
                    .is_some_and(|cell| cell.col_span == 1);
                (!prev_occupied && !next_occupied && single_col).then_some(c)
            } else {
                None
            }
        } else {
            None
        };
        if let Some(c) = single_col_pos
            && let Some(cur) = grid_rows.get_mut(idx)
            && let Some(mut cell) = cur.cells.get_mut(c).and_then(Option::take)
            && let Some(prev_row) = collapsed.last_mut()
            && let Some(slot) = prev_row.cells.get_mut(c)
        {
            cell.row_span = 2;
            *slot = Some(cell);
            idx += 1;
            continue;
        }
        // Take row into collapsed.
        if let Some(cur) = grid_rows.get_mut(idx) {
            collapsed.push(GridRow {
                y: cur.y,
                bold: cur.bold,
                cells: std::mem::take(&mut cur.cells),
            });
        }
        idx += 1;
    }

    let num_rows = collapsed.len();
    if num_rows < 2 {
        return TableScan::None;
    }

    // Determine header rows.
    let all_bold = collapsed.iter().all(|r| r.bold);
    let mut head_rows = 0usize;
    if !all_bold && collapsed.first().is_some_and(|r| r.bold) {
        head_rows = 1;
        while collapsed.get(head_rows).is_some_and(|r| r.bold) {
            head_rows += 1;
        }
    }
    // If row 0 has a spanning cell (col_span > 1) and row 1 has blank column 0
    // with sub-headers in remaining columns, include row 1 in header.
    if head_rows <= 1
        && num_rows >= 3
        && let (Some(r0), Some(r1)) = (collapsed.first(), collapsed.get(1))
    {
        let row0_has_span = r0.cells.iter().flatten().any(|c| c.col_span > 1);
        let row1_blank_first = !row_slot_occupied(r1, 0)
            && r1
                .cells
                .get(1..)
                .is_some_and(|s| s.iter().any(Option::is_some));
        if row0_has_span && row1_blank_first {
            head_rows = 2;
        }
    }
    if head_rows >= num_rows {
        head_rows = 0;
    }

    // Clamp any pre-existing row_spans so they never cross the header/body
    // boundary or exceed the table, and build an exact occupancy matrix
    // `occupied` covering every cell's full `(row..row+row_span, col..col+col_span)`.
    let mut occupied = BoolGrid::new(num_rows, k);
    for (r, row) in collapsed.iter_mut().enumerate() {
        let section_end = if r < head_rows { head_rows } else { num_rows };
        for (c, slot) in row.cells.iter_mut().enumerate() {
            if let Some(cell) = slot {
                cell.col_span = cell.col_span.clamp(1, k - c);
                cell.row_span = cell.row_span.clamp(1, section_end - r);
                occupied.fill_rect(r, c, cell.row_span, cell.col_span);
            }
        }
    }

    let row_y = |rows: &[GridRow<'_>], r: usize| rows.get(r).map_or(0.0, |row| row.y);
    let cell_spans = |rows: &[GridRow<'_>], r: usize, c: usize| {
        rows.get(r)
            .and_then(|row| row.cells.get(c))
            .and_then(Option::as_ref)
            .map(|cell| (cell.col_span, cell.row_span))
    };
    // Expand multi-row header col_span / row_span while strictly honoring `occupied`.
    if head_rows >= 2 {
        for r in 0..head_rows {
            // Left-aligned header cell above sub-headers in c..=c1.
            let mut c = 0usize;
            while c < k {
                if let Some((mut cs, rs)) = cell_spans(&collapsed, r, c) {
                    if r + 1 < head_rows {
                        while c + cs < k
                            && (r..r + rs).all(|rr| !occupied.get(rr, c + cs))
                            && cell_spans(&collapsed, r + 1, c).is_some()
                            && cell_spans(&collapsed, r + 1, c + cs).is_some()
                        {
                            occupied.fill_rect(r, c + cs, rs, 1);
                            cs += 1;
                        }
                    }
                    if let Some(cell_mut) = collapsed
                        .get_mut(r)
                        .and_then(|row| row.cells.get_mut(c))
                        .and_then(Option::as_mut)
                    {
                        cell_mut.col_span = cs;
                    }
                    c += cs;
                } else {
                    c += 1;
                }
            }
            // Header cells whose column is genuinely unoccupied in the sub-header row(s) below.
            for (c, &(tx0, tx1)) in tracks.iter().enumerate().take(k) {
                let Some((1, mut rs)) = cell_spans(&collapsed, r, c) else {
                    continue;
                };
                while r + rs < head_rows
                    && !occupied.get(r + rs, c)
                    && !has_h_rule_between(
                        rules,
                        row_y(&collapsed, r + rs - 1),
                        row_y(&collapsed, r + rs),
                        tx0,
                        tx1,
                    )
                {
                    occupied.set(r + rs, c, true);
                    rs += 1;
                }
                if let Some(cell_mut) = collapsed
                    .get_mut(r)
                    .and_then(|row| row.cells.get_mut(c))
                    .and_then(Option::as_mut)
                {
                    cell_mut.row_span = rs;
                }
            }
        }
    }

    // Expand grouped first-column row_span in body rows (when column 0 is
    // unoccupied below a populated cell and other columns are populated
    // without an intervening horizontal rule).
    let (t0x0, t0x1) = tracks.first().copied().unwrap_or((0.0, 0.0));
    let mut r = head_rows;
    while r < num_rows {
        let Some((1, mut rs)) = cell_spans(&collapsed, r, 0) else {
            r += 1;
            continue;
        };
        while r + rs < num_rows
            && !occupied.get(r + rs, 0)
            && collapsed
                .get(r + rs)
                .and_then(|row| row.cells.get(1..))
                .is_some_and(|s| s.iter().any(Option::is_some))
            && !has_h_rule_between(
                rules,
                row_y(&collapsed, r + rs - 1),
                row_y(&collapsed, r + rs),
                t0x0,
                t0x1,
            )
        {
            occupied.set(r + rs, 0, true);
            rs += 1;
        }
        if let Some(cell_mut) = collapsed
            .get_mut(r)
            .and_then(|row| row.cells.get_mut(0))
            .and_then(Option::as_mut)
        {
            cell_mut.row_span = rs;
        }
        r += rs.max(1);
    }

    // Build Pandoc rows while strictly respecting covered slots for row_span / col_span
    // so every row satisfies `sum(col_span) + carried_row_spans == k`.
    let build_section = |rows: &[GridRow<'_>], is_header: bool| -> Vec<Row> {
        let mut covered = BoolGrid::new(rows.len(), k);
        let mut out = Vec::with_capacity(rows.len());
        for (ri, row) in rows.iter().enumerate() {
            let mut pandoc_cells = Vec::new();
            let mut c = 0usize;
            while c < k {
                if covered.get(ri, c) {
                    c += 1;
                    continue;
                }
                if let Some(cell) = row.cells.get(c).and_then(Option::as_ref) {
                    let max_cs = cell.col_span.min(k - c).max(1);
                    let mut cs = 1usize;
                    while cs < max_cs && !covered.get(ri, c + cs) {
                        cs += 1;
                    }
                    let max_rs = cell.row_span.min(rows.len() - ri).max(1);
                    let mut rs = 1usize;
                    while rs < max_rs
                        && rows.get(ri + rs).is_some_and(|nr| {
                            (c..c + cs)
                                .all(|cc| !covered.get(ri + rs, cc) && !row_slot_occupied(nr, cc))
                        })
                    {
                        rs += 1;
                    }
                    covered.fill_rect(ri, c, rs, cs);
                    let plain_refs: Vec<&TextRun> = cell.runs.iter().map(|&(run, _)| run).collect();
                    let ignore = if is_header {
                        Ignore::uniform(&plain_refs)
                    } else {
                        Ignore::default()
                    };
                    let inlines = assemble_with_scripts(&cell.runs, ignore);
                    pandoc_cells.push(Cell {
                        row_span: rs as i64,
                        col_span: cs as i64,
                        content: if inlines.is_empty() {
                            Vec::new()
                        } else {
                            vec![Block::Plain(inlines)]
                        },
                        ..Cell::default()
                    });
                    c += cs;
                } else {
                    covered.set(ri, c, true);
                    pandoc_cells.push(Cell::default());
                    c += 1;
                }
            }
            out.push(Row {
                attr: Attr::default(),
                cells: pandoc_cells,
            });
        }
        out
    };

    let Some((head, body_rows)) = collapsed.split_at_checked(head_rows) else {
        return TableScan::None;
    };
    let head = build_section(head, true);
    let body_rows = build_section(body_rows, false);
    *cells_left -= budget_cells;
    let table = Table {
        attr: Attr::default(),
        caption: Caption::default(),
        col_specs: vec![ColSpec::default(); k],
        head: TableHead {
            attr: Attr::default(),
            rows: head,
        },
        bodies: vec![TableBody {
            body: body_rows,
            ..TableBody::default()
        }],
        foot: TableFoot::default(),
    };
    debug_assert!(
        verify_table_grid_invariant(&table),
        "whitespace table violates Pandoc grid invariant"
    );
    TableScan::Table(Block::Table(Box::new(table)), count)
}
