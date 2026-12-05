//! Merged-cell table recovery for untagged PDF pages.
//!
//! Recovers both ruled grid tables (from horizontal and vertical vector rules
//! and rectangles) and whitespace-aligned multi-column tables with `col_span`
//! and `row_span` populated on Pandoc [`Cell`] values.

use weavon_ast::SortCold as _;
use weavon_ast::{
    Attr, Block, Caption, Cell, ColSpec, Row, Table, TableBody, TableFoot, TableHead,
};
use weavon_core::{Context, Result};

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
        while self.parent[x] != x {
            let p = self.parent[x];
            self.parent[x] = self.parent[p];
            x = p;
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            self.parent[rb] = ra;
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
    if horizontal {
        rules.sort_cold_by(|a, b| a.y0.total_cmp(&b.y0).then(a.x0.total_cmp(&b.x0)));
    } else {
        rules.sort_cold_by(|a, b| a.x0.total_cmp(&b.x0).then(a.y0.total_cmp(&b.y0)));
    }
    let mut clusters: Vec<Vec<PageRule>> = Vec::new();
    for rule in rules {
        let key = if horizontal { rule.y0 } else { rule.x0 };
        if let Some(last) = clusters.last_mut()
            && let Some(first) = last.first()
        {
            let first_key = if horizontal { first.y0 } else { first.x0 };
            if (key - first_key).abs() <= AXIS_TOL {
                last.push(rule);
                continue;
            }
        }
        clusters.push(vec![rule]);
    }
    let mut merged = Vec::new();
    for mut cluster in clusters {
        if horizontal {
            cluster.sort_cold_by(|a, b| a.x0.total_cmp(&b.x0));
            let y_avg =
                cluster.iter().map(|r| (r.y0 + r.y1) * 0.5).sum::<f64>() / (cluster.len() as f64);
            let mut cur: Option<(f64, f64)> = None;
            for r in cluster {
                match cur {
                    Some((x0, x1)) if r.x0 <= x1 + GAP_TOL => cur = Some((x0, x1.max(r.x1))),
                    Some((x0, x1)) => {
                        merged.push(PageRule {
                            x0,
                            y0: y_avg,
                            x1,
                            y1: y_avg,
                            horizontal: true,
                        });
                        cur = Some((r.x0, r.x1));
                    }
                    None => cur = Some((r.x0, r.x1)),
                }
            }
            if let Some((x0, x1)) = cur {
                merged.push(PageRule {
                    x0,
                    y0: y_avg,
                    x1,
                    y1: y_avg,
                    horizontal: true,
                });
            }
        } else {
            cluster.sort_cold_by(|a, b| a.y0.total_cmp(&b.y0));
            let x_avg =
                cluster.iter().map(|r| (r.x0 + r.x1) * 0.5).sum::<f64>() / (cluster.len() as f64);
            let mut cur: Option<(f64, f64)> = None;
            for r in cluster {
                match cur {
                    Some((y0, y1)) if r.y0 <= y1 + GAP_TOL => cur = Some((y0, y1.max(r.y1))),
                    Some((y0, y1)) => {
                        merged.push(PageRule {
                            x0: x_avg,
                            y0,
                            x1: x_avg,
                            y1,
                            horizontal: false,
                        });
                        cur = Some((r.y0, r.y1));
                    }
                    None => cur = Some((r.y0, r.y1)),
                }
            }
            if let Some((y0, y1)) = cur {
                merged.push(PageRule {
                    x0: x_avg,
                    y0,
                    x1: x_avg,
                    y1,
                    horizontal: false,
                });
            }
        }
    }
    merged
}

/// Clusters sorted coordinates within `tol` and returns cluster averages.
fn cluster_coords(mut coords: Vec<f64>, tol: f64, descending: bool) -> Vec<f64> {
    if coords.is_empty() {
        return coords;
    }
    coords.sort_cold_by(f64::total_cmp);
    let mut out = Vec::new();
    let mut sum = coords[0];
    let mut count = 1usize;
    let mut anchor = coords[0];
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

    let mut comp_h: std::collections::BTreeMap<usize, Vec<PageRule>> =
        std::collections::BTreeMap::new();
    let mut comp_v: std::collections::BTreeMap<usize, Vec<PageRule>> =
        std::collections::BTreeMap::new();
    for (hi, &h) in h_rules.iter().enumerate() {
        comp_h.entry(uf.find(hi)).or_default().push(h);
    }
    for (vi, &v) in v_rules.iter().enumerate() {
        comp_v.entry(uf.find(h_len + vi)).or_default().push(v);
    }

    let mut grids = Vec::new();
    for (root, ch) in comp_h {
        let Some(cv) = comp_v.remove(&root) else {
            continue;
        };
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
        for (idx, &run) in runs.iter().enumerate() {
            if consumed[idx] {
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

        // Compute internal wall matrices.
        let mut v_wall = vec![vec![false; num_cols]; num_rows];
        for r in 0..num_rows {
            for c in 1..num_cols {
                let x = xs[c];
                v_wall[r][c] = cv.iter().any(|v| {
                    (v.x0 - x).abs() <= 3.0
                        && overlap_fraction(v.y0, v.y1, ys[r + 1], ys[r]) >= 0.45
                });
            }
        }
        let mut h_wall = vec![vec![false; num_cols]; num_rows];
        for r in 1..num_rows {
            let y = ys[r];
            for c in 0..num_cols {
                h_wall[r][c] = ch.iter().any(|h| {
                    (h.y0 - y).abs() <= 3.0
                        && overlap_fraction(h.x0, h.x1, xs[c], xs[c + 1]) >= 0.45
                });
            }
        }

        // Partition the grid into rectangular merged cells.
        let mut visited = vec![vec![false; num_cols]; num_rows];
        let mut cell_specs: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); num_rows];
        for r in 0..num_rows {
            for c in 0..num_cols {
                if visited[r][c] {
                    continue;
                }
                let mut col_span = 1usize;
                while c + col_span < num_cols
                    && !v_wall[r][c + col_span]
                    && !visited[r][c + col_span]
                {
                    col_span += 1;
                }
                let mut row_span = 1usize;
                while r + row_span < num_rows {
                    let next_r = r + row_span;
                    let open_top =
                        (0..col_span).all(|dc| !h_wall[next_r][c + dc] && !visited[next_r][c + dc]);
                    let no_inner_v = (1..col_span).all(|dc| !v_wall[next_r][c + dc]);
                    let left_aligned = c == 0 || v_wall[next_r][c];
                    let right_aligned = c + col_span == num_cols || v_wall[next_r][c + col_span];
                    if open_top && no_inner_v && left_aligned && right_aligned {
                        row_span += 1;
                    } else {
                        break;
                    }
                }
                for row_vis in &mut visited[r..r + row_span] {
                    for slot in &mut row_vis[c..c + col_span] {
                        *slot = true;
                    }
                }
                cell_specs[r].push((c, row_span, col_span));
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
            let mut placed = false;
            'search: for (r, specs) in cell_specs.iter().enumerate() {
                for (si, &(c, rs, cs)) in specs.iter().enumerate() {
                    if cx >= xs[c] - 3.0
                        && cx <= xs[c + cs] + 3.0
                        && cy >= ys[r + rs] - 3.0
                        && cy <= ys[r] + 3.0
                    {
                        cell_runs[r][si].push(run);
                        matched_indices.push(run_idx);
                        placed = true;
                        break 'search;
                    }
                }
            }
            if !placed {
                // Keep unmatched runs near border out of consumed set.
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
            for runs in &cell_runs[r] {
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
            let cells = cell_specs[r]
                .iter()
                .zip(&cell_runs[r])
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
            consumed[idx] = true;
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
    let k = tracks.len();
    if k == 0 {
        return None;
    }
    let tol = 0.6 * size.max(1.0);
    if sx1 < tracks[0].0 - 2.5 * size || sx0 > tracks[k - 1].1 + 2.5 * size {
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
    for [prev, line] in lookahead.array_windows::<2>() {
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
    for pair in tracks.windows(2) {
        if pair[0].1 >= pair[1].0 {
            // Fall back to seed spans if merged tracks overlapped.
            tracks = (0..target_cols)
                .map(|c| (seed.span_start(c), seed.span_end(c)))
                .collect();
            break;
        }
    }
    if tracks.windows(2).any(|p| p[0].1 >= p[1].0) {
        return TableScan::None;
    }

    let k = tracks.len();
    let mut bounds = Vec::with_capacity(k + 1);
    let (Some(&(left, _)), Some(&(_, right))) = (tracks.first(), tracks.last()) else {
        return TableScan::None;
    };
    bounds.push(left);
    for &[(_, prev_right), (next_left, _)] in tracks.array_windows::<2>() {
        bounds.push((prev_right + next_left) * 0.5);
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
                let start_near = (sx0 - tracks[span_idx].0).abs() <= 2.0 * line.size;
                let overlaps = sx0 < tracks[span_idx].1 && sx1 > tracks[span_idx].0;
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
        if line.spans.len() == 1 && line_index > anchor {
            let (_, c0, c1) = placements[0];
            if c0 != c1 && !line.bold() {
                break;
            }
        }
        mapped_rows.push((line_index, placements));
    }

    // Trim trailing 1-span lines so we never absorb body paragraphs after a table.
    while mapped_rows
        .last()
        .is_some_and(|&(line_idx, _)| lines[line_idx].spans.len() == 1)
    {
        mapped_rows.pop();
    }
    let Some(&(last_line_idx, _)) = mapped_rows.last() else {
        return TableScan::None;
    };
    let count = last_line_idx + 1 - start;
    let multi_span_rows = mapped_rows
        .iter()
        .filter(|&&(line_idx, _)| lines[line_idx].spans.len() >= 2)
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
        let line = &lines[line_idx];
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
            cells[c0] = Some(GridCell {
                runs: tagged,
                col_span: c1 - c0 + 1,
                row_span: 1,
            });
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
        let is_centered_rowspan = if idx > 0 && idx + 1 < grid_rows.len() {
            let populated: Vec<usize> = grid_rows[idx]
                .cells
                .iter()
                .enumerate()
                .filter_map(|(c, cell)| cell.as_ref().map(|_| c))
                .collect();
            if populated.len() == 1 {
                let c = populated[0];
                let prev_idx = collapsed.len() - 1;
                let prev_occupied = collapsed.iter().enumerate().any(|(ri, row)| {
                    row.cells.iter().enumerate().any(|(cc, cell)| {
                        cell.as_ref().is_some_and(|cell| {
                            c >= cc && c < cc + cell.col_span && ri + cell.row_span > prev_idx
                        })
                    })
                });
                let next_occupied = row_slot_occupied(&grid_rows[idx + 1], c);
                let single_col = grid_rows[idx].cells[c]
                    .as_ref()
                    .is_some_and(|cell| cell.col_span == 1);
                !prev_occupied && !next_occupied && single_col
            } else {
                false
            }
        } else {
            false
        };
        if is_centered_rowspan
            && let Some(c) = grid_rows[idx].cells.iter().position(Option::is_some)
            && let Some(mut cell) = grid_rows[idx].cells[c].take()
            && let Some(prev_row) = collapsed.last_mut()
        {
            cell.row_span = 2;
            prev_row.cells[c] = Some(cell);
            idx += 1;
            continue;
        }
        // Take row into collapsed.
        let row = GridRow {
            y: grid_rows[idx].y,
            bold: grid_rows[idx].bold,
            cells: std::mem::take(&mut grid_rows[idx].cells),
        };
        collapsed.push(row);
        idx += 1;
    }

    let num_rows = collapsed.len();
    if num_rows < 2 {
        return TableScan::None;
    }

    // Determine header rows.
    let all_bold = collapsed.iter().all(|r| r.bold);
    let mut head_rows = 0usize;
    if !all_bold && collapsed[0].bold {
        head_rows = 1;
        while head_rows < num_rows && collapsed[head_rows].bold {
            head_rows += 1;
        }
    }
    // If row 0 has a spanning cell (col_span > 1) and row 1 has blank column 0
    // with sub-headers in remaining columns, include row 1 in header.
    if head_rows <= 1 && num_rows >= 3 {
        let row0_has_span = collapsed[0].cells.iter().flatten().any(|c| c.col_span > 1);
        let row1_blank_first = !row_slot_occupied(&collapsed[1], 0)
            && collapsed[1].cells[1..].iter().any(Option::is_some);
        if row0_has_span && row1_blank_first {
            head_rows = 2;
        }
    }
    if head_rows >= num_rows {
        head_rows = 0;
    }

    // Clamp any pre-existing row_spans so they never cross the header/body
    // boundary or exceed the table, and build an exact occupancy matrix
    // `occupied[row][col]` covering every cell's full `(row..row+row_span, col..col+col_span)`.
    let mut occupied = vec![vec![false; k]; num_rows];
    for (r, row) in collapsed.iter_mut().enumerate() {
        let section_end = if r < head_rows { head_rows } else { num_rows };
        for (c, slot) in row.cells.iter_mut().enumerate() {
            if let Some(cell) = slot {
                cell.col_span = cell.col_span.clamp(1, k - c);
                cell.row_span = cell.row_span.clamp(1, section_end - r);
                for occ_row in occupied.iter_mut().skip(r).take(cell.row_span) {
                    if let Some(slots) = occ_row.get_mut(c..c + cell.col_span) {
                        slots.fill(true);
                    }
                }
            }
        }
    }

    // Expand multi-row header col_span / row_span while strictly honoring `occupied`.
    if head_rows >= 2 {
        for r in 0..head_rows {
            // Left-aligned header cell above sub-headers in c..=c1.
            let mut c = 0usize;
            while c < k {
                if let Some(cell) = &collapsed[r].cells[c] {
                    let mut cs = cell.col_span;
                    let rs = cell.row_span;
                    if r + 1 < head_rows {
                        while c + cs < k
                            && (r..r + rs).all(|rr| !occupied[rr][c + cs])
                            && collapsed[r + 1].cells[c].is_some()
                            && collapsed[r + 1].cells[c + cs].is_some()
                        {
                            for occ_row in &mut occupied[r..r + rs] {
                                occ_row[c + cs] = true;
                            }
                            cs += 1;
                        }
                    }
                    if let Some(cell_mut) = &mut collapsed[r].cells[c] {
                        cell_mut.col_span = cs;
                    }
                    c += cs;
                } else {
                    c += 1;
                }
            }
            // Header cells whose column is genuinely unoccupied in the sub-header row(s) below.
            for (c, &(tx0, tx1)) in tracks.iter().enumerate().take(k) {
                let mut rs = match &collapsed[r].cells[c] {
                    Some(cell) if cell.col_span == 1 => cell.row_span,
                    _ => continue,
                };
                while r + rs < head_rows
                    && !occupied[r + rs][c]
                    && !has_h_rule_between(
                        rules,
                        collapsed[r + rs - 1].y,
                        collapsed[r + rs].y,
                        tx0,
                        tx1,
                    )
                {
                    occupied[r + rs][c] = true;
                    rs += 1;
                }
                if let Some(cell_mut) = &mut collapsed[r].cells[c] {
                    cell_mut.row_span = rs;
                }
            }
        }
    }

    // Expand grouped first-column row_span in body rows (when column 0 is
    // unoccupied below a populated cell and other columns are populated
    // without an intervening horizontal rule).
    let mut r = head_rows;
    while r < num_rows {
        let mut rs = match &collapsed[r].cells[0] {
            Some(cell) if cell.col_span == 1 => cell.row_span,
            _ => {
                r += 1;
                continue;
            }
        };
        while r + rs < num_rows
            && !occupied[r + rs][0]
            && collapsed[r + rs].cells[1..].iter().any(Option::is_some)
            && !has_h_rule_between(
                rules,
                collapsed[r + rs - 1].y,
                collapsed[r + rs].y,
                tracks[0].0,
                tracks[0].1,
            )
        {
            occupied[r + rs][0] = true;
            rs += 1;
        }
        if let Some(cell_mut) = &mut collapsed[r].cells[0] {
            cell_mut.row_span = rs;
        }
        r += rs.max(1);
    }

    // Build Pandoc rows while strictly respecting covered slots for row_span / col_span
    // so every row satisfies `sum(col_span) + carried_row_spans == k`.
    let build_section = |rows: &[GridRow<'_>], is_header: bool| -> Vec<Row> {
        let mut covered = vec![vec![false; k]; rows.len()];
        let mut out = Vec::with_capacity(rows.len());
        for (ri, row) in rows.iter().enumerate() {
            let mut pandoc_cells = Vec::new();
            let mut c = 0usize;
            while c < k {
                if covered[ri][c] {
                    c += 1;
                    continue;
                }
                if let Some(cell) = &row.cells[c] {
                    let max_cs = cell.col_span.min(k - c).max(1);
                    let mut cs = 1usize;
                    while cs < max_cs && !covered[ri][c + cs] {
                        cs += 1;
                    }
                    let max_rs = cell.row_span.min(rows.len() - ri).max(1);
                    let mut rs = 1usize;
                    while rs < max_rs
                        && (c..c + cs).all(|cc| {
                            !covered[ri + rs][cc] && !row_slot_occupied(&rows[ri + rs], cc)
                        })
                    {
                        rs += 1;
                    }
                    for cov_row in covered.iter_mut().skip(ri).take(rs) {
                        if let Some(slots) = cov_row.get_mut(c..c + cs) {
                            slots.fill(true);
                        }
                    }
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
                    covered[ri][c] = true;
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
