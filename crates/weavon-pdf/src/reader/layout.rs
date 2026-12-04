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

/// Maximum recursive XY-cut depth to bound work on adversarial layouts.
const MAX_XY_CUT_DEPTH: usize = 12;

/// Minimum vertical gutter width between prose columns, in body font sizes.
const MIN_GUTTER_BODY_MULT: f64 = 1.2;

/// Minimum horizontal gap between stacked regions, in median line pitches.
const MIN_HORIZONTAL_GAP_MULT: f64 = 1.5;

/// A segmented reading-order region on an untagged page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RegionKind {
    /// A full-width band (for example title, abstract, or full-width figure).
    FullWidth,
    /// One column inside a multi-column split.
    Column,
    /// Small-print footnote block below the main body.
    Footnote,
}

/// One segmented region of text runs in reading order.
pub(crate) struct Region<'r> {
    /// Bounding box `[x0, y0, x1, y1]` in PDF user space (y increases upward).
    #[allow(dead_code)]
    pub(crate) bbox: [f64; 4],
    /// Text runs belonging to this region.
    pub(crate) runs: Vec<&'r TextRun>,
    /// Semantic kind of this region.
    #[allow(dead_code)]
    pub(crate) kind: RegionKind,
}

/// Identifies text run indices on each page that belong to repeated running
/// headers or footers across documents with 3 or more pages.
pub(crate) fn running_header_footer_runs(
    contents: &[PageContent],
    page_heights: &[f64],
    body: f64,
) -> Vec<std::collections::HashSet<usize>> {
    use std::collections::{HashMap, HashSet};

    let page_count = contents.len();
    let mut ignored: Vec<HashSet<usize>> = (0..page_count).map(|_| HashSet::new()).collect();
    if page_count < 3 {
        return ignored;
    }

    // Group lines near top 12% or bottom 12% of each page by (band, y_bucket, normalized_text).
    type Key = (u8, i32, String);
    let mut occurrences: HashMap<Key, Vec<(usize, Vec<usize>)>> = HashMap::new();
    let bucket_size = (body * 0.9).max(6.0);

    for (page_idx, content) in contents.iter().enumerate() {
        let height = page_heights
            .get(page_idx)
            .copied()
            .unwrap_or(792.0)
            .max(1.0);
        let mut indexed: Vec<(usize, &TextRun)> = content
            .runs
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.is_artifact && !r.text.trim().is_empty())
            .collect();
        indexed.sort_by(|a, b| b.1.y.total_cmp(&a.1.y).then(a.1.x.total_cmp(&b.1.x)));

        type LineGroup<'r> = (f64, f64, Vec<(usize, &'r TextRun)>);
        let mut line_groups: Vec<LineGroup<'_>> = Vec::new();
        for (run_idx, run) in indexed {
            if let Some(last) = line_groups.last_mut()
                && (last.0 - run.y).abs() <= 0.4 * last.1.max(run.font_size).max(0.1)
            {
                last.1 = last.1.max(run.font_size);
                last.2.push((run_idx, run));
                continue;
            }
            line_groups.push((run.y, run.font_size, vec![(run_idx, run)]));
        }

        let top_cut = height * 0.88;
        let bot_cut = height * 0.12;
        for (y, _size, mut group) in line_groups {
            let band = if y >= top_cut {
                1u8
            } else if y <= bot_cut {
                2u8
            } else {
                continue;
            };
            group.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
            let text: String = group
                .iter()
                .map(|(_, r)| r.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let norm = normalize_running_text(&text);
            if norm.is_empty() || norm.chars().count() > 140 {
                continue;
            }
            let y_bucket = (y / bucket_size).round() as i32;
            let run_indices: Vec<usize> = group.into_iter().map(|(idx, _)| idx).collect();
            occurrences
                .entry((band, y_bucket, norm))
                .or_default()
                .push((page_idx, run_indices));
        }
    }

    let min_pages = 3usize.max((page_count * 6).div_ceil(10));
    for entries in occurrences.values() {
        let mut distinct_pages = HashSet::new();
        for (page_idx, _) in entries {
            distinct_pages.insert(*page_idx);
        }
        if distinct_pages.len() >= min_pages {
            for (page_idx, run_indices) in entries {
                ignored[*page_idx].extend(run_indices.iter().copied());
            }
        }
    }
    ignored
}

/// Replaces digits with `#` and collapses whitespace so page numbers
/// (`"Page 1"`, `"Page 2"`) match across pages.
fn normalize_running_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_space = true;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else if ch.is_ascii_digit() {
            out.push('#');
            prev_space = false;
        } else {
            out.push(ch.to_ascii_lowercase());
            prev_space = false;
        }
    }
    out.trim_end().to_owned()
}

/// Returns `true` when strong RTL script characters outnumber strong LTR
/// letters in `runs` (sampling up to 256 alphabetic characters so huge text
/// pages stay O(1)).
fn is_mostly_rtl(runs: &[&TextRun]) -> bool {
    let mut rtl = 0usize;
    let mut ltr = 0usize;
    for run in runs {
        for ch in run.text.chars() {
            let cp = ch as u32;
            if matches!(
                cp,
                0x0590..=0x05FF
                    | 0x0600..=0x06FF
                    | 0x0750..=0x077F
                    | 0x08A0..=0x08FF
                    | 0xFB1D..=0xFDFF
                    | 0xFE70..=0xFEFF
            ) {
                rtl += 1;
            } else if ch.is_alphabetic() {
                ltr += 1;
            }
            if rtl + ltr >= 256 {
                return rtl > ltr && rtl >= 3;
            }
        }
    }
    rtl > ltr && rtl >= 3
}

/// Bounding box `[x0, y0, x1, y1]` of `runs`.
fn runs_bbox(runs: &[&TextRun]) -> [f64; 4] {
    let mut x0 = f64::INFINITY;
    let mut y0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y1 = f64::NEG_INFINITY;
    for r in runs {
        x0 = x0.min(r.x);
        x1 = x1.max(r.end_x.max(r.x));
        y0 = y0.min(r.y);
        y1 = y1.max(r.y + r.font_size.max(1.0));
    }
    if !x0.is_finite() {
        [0.0, 0.0, 0.0, 0.0]
    } else {
        [x0, y0, x1, y1]
    }
}

/// Groups borrowed runs into baseline-sorted lines.
fn lines_of_refs<'r>(runs: &[&'r TextRun]) -> Vec<Line<'r>> {
    let mut sorted: Vec<&'r TextRun> = runs
        .iter()
        .copied()
        .filter(|run| !run.is_artifact && !run.text.trim().is_empty())
        .collect();
    sorted.sort_by(|a, b| b.y.total_cmp(&a.y).then(a.x.total_cmp(&b.x)));
    let mut lines: Vec<Line<'r>> = Vec::new();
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

/// Computes the median vertical pitch between consecutive lines.
fn median_line_pitch(lines: &[Line<'_>], body: f64) -> f64 {
    let mut deltas: Vec<f64> = lines
        .windows(2)
        .map(|pair| pair[0].y - pair[1].y)
        .filter(|delta| *delta > 0.2 * body && *delta < 3.0 * body)
        .collect();
    if deltas.is_empty() {
        return 1.2 * body;
    }
    deltas.sort_by(f64::total_cmp);
    deltas[deltas.len() / 2]
}

/// Returns the number of words in `text` for the prose test. Chinese,
/// Japanese and Korean text has no spaces between words, so each two CJK
/// characters count as one word.
fn prose_words(text: &str) -> usize {
    let cjk = text.chars().filter(|c| is_cjk(*c)).count();
    let spaced = text
        .split_whitespace()
        .filter(|word| !word.chars().all(is_cjk))
        .count();
    spaced + cjk.div_ceil(2)
}

/// Returns `true` for a Han, kana or Hangul character.
fn is_cjk(c: char) -> bool {
    matches!(
        u32::from(c),
        0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF66..=0xFF9F
            | 0x20000..=0x3134F
    )
}

/// Returns `true` when splitting `runs` at `cut_x` yields two genuine prose
/// columns rather than a narrow data table.
fn is_prose_column_split(left: &[&TextRun], right: &[&TextRun], body: f64) -> bool {
    let left_lines = lines_of_refs(left);
    let right_lines = lines_of_refs(right);
    if left_lines.len() < 2 || right_lines.len() < 2 {
        return false;
    }
    let stats = |lines: &[Line<'_>]| -> (f64, f64, f64) {
        let mut max_w = 0.0f64;
        let mut sum_chars = 0usize;
        let mut sum_words = 0usize;
        for line in lines {
            let x0 = line.runs.first().map_or(0.0, |r| r.x);
            let x1 = line.runs.last().map_or(0.0, |r| r.end_x.max(r.x));
            max_w = max_w.max(x1 - x0);
            let text = line.text();
            sum_chars += text.chars().count();
            sum_words += prose_words(&text);
        }
        let n = lines.len().max(1) as f64;
        (max_w, sum_chars as f64 / n, sum_words as f64 / n)
    };
    let (lw, lchars, lwords) = stats(&left_lines);
    let (rw, rchars, rwords) = stats(&right_lines);

    // Narrow 2-column key/value tables have short cells on at least one side
    // and identical row Y baselines. Prose columns are wide (>= 10 * body) with
    // multi-word sentences, or have staggered vertical baselines.
    let wide_prose = lw >= 10.0 * body
        && rw >= 10.0 * body
        && (lwords >= 2.5 || rwords >= 2.5)
        && (lchars >= 16.0 || rchars >= 16.0);
    if wide_prose {
        return true;
    }

    // Check staggered baselines (independent paragraphs / headings across columns)
    // in O(L + R) using the fact that both line lists are sorted by descending Y.
    if left_lines.len() >= 3 && right_lines.len() >= 3 {
        let tol = 0.45 * body.max(1.0);
        let unmatched = |a: &[Line<'_>], b: &[Line<'_>]| -> usize {
            let mut j = 0usize;
            let mut count = 0usize;
            for line in a {
                while j < b.len() && b[j].y > line.y + tol {
                    j += 1;
                }
                let matched = j < b.len() && (b[j].y - line.y).abs() <= tol;
                if !matched {
                    count += 1;
                }
            }
            count
        };
        let unmatched_left = unmatched(&left_lines, &right_lines);
        let unmatched_right = unmatched(&right_lines, &left_lines);
        let total = left_lines.len() + right_lines.len();
        if (unmatched_left + unmatched_right) * 5 > total && (lchars >= 12.0 || rchars >= 12.0) {
            return true;
        }
    }
    false
}

/// Finds a clean vertical whitespace gutter (`>= 1.2 * body` wide) across `runs`
/// with zero runs straddling it. Returns the cut X coordinate if it passes the
/// prose-column check.
fn find_vertical_cut(runs: &[&TextRun], body: f64) -> Option<f64> {
    if runs.len() < 4 {
        return None;
    }
    let min_gutter = MIN_GUTTER_BODY_MULT * body.max(1.0);
    // Sweep X intervals of all runs to find maximal empty gaps.
    let mut intervals: Vec<(f64, f64)> =
        runs.iter().map(|r| (r.x, r.end_x.max(r.x + 0.1))).collect();
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));

    let mut cur_end = intervals[0].1;
    let mut best: Option<(f64, f64)> = None; // (gap_width, cut_x)
    for (x0, x1) in intervals.into_iter().skip(1) {
        let gap = x0 - cur_end;
        if gap >= min_gutter {
            let cut_x = (cur_end + x0) * 0.5;
            if best.is_none_or(|(best_gap, _)| gap > best_gap) {
                best = Some((gap, cut_x));
            }
        }
        cur_end = cur_end.max(x1);
    }

    let (_, cut_x) = best?;
    let left: Vec<&TextRun> = runs
        .iter()
        .copied()
        .filter(|r| (r.x + r.end_x) * 0.5 < cut_x)
        .collect();
    let right: Vec<&TextRun> = runs
        .iter()
        .copied()
        .filter(|r| (r.x + r.end_x) * 0.5 >= cut_x)
        .collect();
    if is_prose_column_split(&left, &right, body) {
        Some(cut_x)
    } else {
        None
    }
}

/// Detects a primary vertical gutter that covers `>= 60%` of the page height
/// even when full-width lines (titles, abstracts, figures) cross it above or
/// below. Returns `(cut_x, y_bands)` separating full-width spanning bands from
/// column bands.
fn find_spanning_band_split<'r>(
    runs: &[&'r TextRun],
    lines: &[Line<'r>],
    body: f64,
) -> Option<Vec<Vec<&'r TextRun>>> {
    if lines.len() < 5 {
        return None;
    }
    let bbox = runs_bbox(runs);
    let page_w = bbox[2] - bbox[0];
    let page_h = bbox[3] - bbox[1];
    if page_w < 22.0 * body || page_h <= 0.0 {
        return None;
    }

    // Quantize candidate gutter positions into 64 horizontal buckets across the
    // page so scoring is strictly O(N) regardless of run count.
    const BUCKETS: usize = 64;
    let min_gutter = MIN_GUTTER_BODY_MULT * body.max(1.0);
    let mut votes = [0usize; BUCKETS];
    let mut sum_x = [0.0f64; BUCKETS];
    for line in lines {
        for idx in 1..line.spans.len() {
            let left_end = line.span_end(idx - 1);
            let right_start = line.span_start(idx);
            let gap = right_start - left_end;
            if gap >= min_gutter {
                let mid = (left_end + right_start) * 0.5;
                if mid > bbox[0] + page_w * 0.15 && mid < bbox[2] - page_w * 0.15 {
                    let norm = ((mid - bbox[0]) / page_w).clamp(0.0, 0.999_999);
                    let bucket = (norm * BUCKETS as f64) as usize;
                    votes[bucket] += 1;
                    sum_x[bucket] += mid;
                }
            }
        }
    }
    let mut ranked: Vec<(usize, f64)> = votes
        .iter()
        .enumerate()
        .filter(|(_, count)| **count >= 2)
        .map(|(idx, count)| (*count, sum_x[idx] / (*count as f64)))
        .collect();
    if ranked.is_empty() {
        return None;
    }
    ranked.sort_by_key(|a| std::cmp::Reverse(a.0));
    ranked.truncate(4);

    let mut best_cut: Option<(f64, usize)> = None;
    for (_, cut_x) in ranked {
        // Check how many lines have NO run crossing `cut_x` (with half-gutter margin).
        let half = min_gutter * 0.5;
        let mut clear_y_min = f64::INFINITY;
        let mut clear_y_max = f64::NEG_INFINITY;
        let mut clear_lines = 0usize;
        let mut spanning_lines = 0usize;
        for line in lines {
            let crosses = line
                .runs
                .iter()
                .any(|r| r.x < cut_x + half && r.end_x > cut_x - half);
            if crosses {
                spanning_lines += 1;
            } else {
                clear_lines += 1;
                clear_y_min = clear_y_min.min(line.y);
                clear_y_max = clear_y_max.max(line.y + line.size);
            }
        }
        if spanning_lines == 0 || clear_lines < 4 {
            continue;
        }
        let clear_frac = (clear_y_max - clear_y_min).max(0.0) / page_h;
        if clear_frac >= 0.60 && best_cut.is_none_or(|(_, best_count)| clear_lines > best_count) {
            best_cut = Some((cut_x, clear_lines));
        }
    }

    let (cut_x, _) = best_cut?;
    let half = min_gutter * 0.5;
    // Partition lines in top-to-bottom order into contiguous full-width vs non-crossing bands.
    let mut bands: Vec<(bool, Vec<&'r TextRun>)> = Vec::new();
    for line in lines {
        let crosses = line
            .runs
            .iter()
            .any(|r| r.x < cut_x + half && r.end_x > cut_x - half);
        if let Some((last_crosses, last_runs)) = bands.last_mut()
            && *last_crosses == crosses
        {
            last_runs.extend(line.runs.iter().copied());
            continue;
        }
        bands.push((crosses, line.runs.clone()));
    }
    if bands.len() <= 1 {
        return None;
    }
    // Verify at least one non-crossing band actually splits into prose columns!
    let has_column_band = bands
        .iter()
        .any(|(crosses, band_runs)| !*crosses && find_vertical_cut(band_runs, body).is_some());
    if !has_column_band {
        return None;
    }
    Some(bands.into_iter().map(|(_, r)| r).collect())
}

/// Finds a clean horizontal whitespace gap (`>= 1.5 * line_pitch`) that splits
/// `runs` into top and bottom sub-regions when it separates a column zone from
/// a non-column zone (or a footnote block). Evaluates at most the 3 largest
/// gaps so total work stays O(N log N) per recursion level.
fn find_horizontal_cut(runs: &[&TextRun], lines: &[Line<'_>], body: f64) -> Option<f64> {
    if lines.len() < 3 {
        return None;
    }
    let pitch = median_line_pitch(lines, body);
    let min_gap = MIN_HORIZONTAL_GAP_MULT * pitch;
    // Precompute suffix maximum font size in O(L) to test footnote zones in O(1).
    let mut suffix_max_size = vec![0.0f64; lines.len()];
    let mut cur_max = 0.0f64;
    for idx in (0..lines.len()).rev() {
        cur_max = cur_max.max(lines[idx].size);
        suffix_max_size[idx] = cur_max;
    }
    // Collect gaps >= min_gap and inspect only the top 3 largest gaps.
    let mut gaps: Vec<(f64, usize)> = Vec::new();
    for idx in 1..lines.len() {
        let gap = lines[idx - 1].y - lines[idx].y;
        if gap >= min_gap {
            gaps.push((gap, idx));
        }
    }
    if gaps.is_empty() {
        return None;
    }
    gaps.sort_by(|a, b| b.0.total_cmp(&a.0));
    gaps.truncate(3);

    // When the whole region already has a clean prose gutter, the columns
    // continue across the gap: a band with only a small table or a few
    // lines on one side must not cut the columns into interleaved bands.
    let mut whole_has_columns: Option<bool> = None;
    for (_, idx) in gaps {
        let cut_y = (lines[idx - 1].y + lines[idx].y) * 0.5;
        let bottom_is_footnote = suffix_max_size[idx] <= body * 0.88 && suffix_max_size[idx] > 0.0;
        if bottom_is_footnote {
            return Some(cut_y);
        }
        let top: Vec<&TextRun> = runs.iter().copied().filter(|r| r.y >= cut_y).collect();
        let bottom: Vec<&TextRun> = runs.iter().copied().filter(|r| r.y < cut_y).collect();
        if top.is_empty() || bottom.is_empty() {
            continue;
        }
        let top_cols = find_vertical_cut(&top, body).is_some();
        let bot_cols = find_vertical_cut(&bottom, body).is_some();
        if top_cols != bot_cols
            && !*whole_has_columns.get_or_insert_with(|| find_vertical_cut(runs, body).is_some())
        {
            return Some(cut_y);
        }
    }
    None
}

/// Recursively segments page runs into reading-order regions via XY-cut.
pub(crate) fn segment_regions<'r>(
    runs: &[&'r TextRun],
    body: f64,
    rtl: bool,
    context: &Context,
) -> Result<Vec<Region<'r>>> {
    let mut out = Vec::new();
    segment_rec(runs, body, rtl, 0, RegionKind::FullWidth, context, &mut out)?;
    Ok(out)
}

fn segment_rec<'r>(
    runs: &[&'r TextRun],
    body: f64,
    rtl: bool,
    depth: usize,
    kind: RegionKind,
    context: &Context,
    out: &mut Vec<Region<'r>>,
) -> Result<()> {
    context.check_deadline()?;
    if runs.is_empty() {
        return Ok(());
    }
    if depth >= MAX_XY_CUT_DEPTH || runs.len() < 4 {
        out.push(Region {
            bbox: runs_bbox(runs),
            runs: runs.to_vec(),
            kind,
        });
        return Ok(());
    }

    let lines = lines_of_refs(runs);

    // 1. If full-width lines sit above/below a clean vertical gutter, split into
    //    horizontal bands first so titles/abstracts read before columns.
    if let Some(bands) = find_spanning_band_split(runs, &lines, body) {
        for band in bands {
            segment_rec(
                &band,
                body,
                rtl,
                depth + 1,
                RegionKind::FullWidth,
                context,
                out,
            )?;
        }
        return Ok(());
    }

    // 2. Clean horizontal split separating a column zone from a single-column zone
    //    or separating small-print footnotes at the bottom.
    if let Some(cut_y) = find_horizontal_cut(runs, &lines, body) {
        let top: Vec<&TextRun> = runs.iter().copied().filter(|r| r.y >= cut_y).collect();
        let bottom: Vec<&TextRun> = runs.iter().copied().filter(|r| r.y < cut_y).collect();
        let bottom_kind = if bottom
            .iter()
            .all(|r| r.font_size <= body * 0.88 && r.font_size > 0.0)
        {
            RegionKind::Footnote
        } else {
            kind
        };
        segment_rec(&top, body, rtl, depth + 1, kind, context, out)?;
        segment_rec(&bottom, body, rtl, depth + 1, bottom_kind, context, out)?;
        return Ok(());
    }

    // 3. Clean vertical prose-column cut (supports 2, 3, ... columns recursively).
    if let Some(cut_x) = find_vertical_cut(runs, body) {
        let left: Vec<&TextRun> = runs
            .iter()
            .copied()
            .filter(|r| (r.x + r.end_x) * 0.5 < cut_x)
            .collect();
        let right: Vec<&TextRun> = runs
            .iter()
            .copied()
            .filter(|r| (r.x + r.end_x) * 0.5 >= cut_x)
            .collect();
        if rtl {
            segment_rec(
                &right,
                body,
                rtl,
                depth + 1,
                RegionKind::Column,
                context,
                out,
            )?;
            segment_rec(
                &left,
                body,
                rtl,
                depth + 1,
                RegionKind::Column,
                context,
                out,
            )?;
        } else {
            segment_rec(
                &left,
                body,
                rtl,
                depth + 1,
                RegionKind::Column,
                context,
                out,
            )?;
            segment_rec(
                &right,
                body,
                rtl,
                depth + 1,
                RegionKind::Column,
                context,
                out,
            )?;
        }
        return Ok(());
    }

    out.push(Region {
        bbox: runs_bbox(runs),
        runs: runs.to_vec(),
        kind,
    });
    Ok(())
}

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
/// of the document. Runs in `ignored` (for example repeated running headers
/// and footers) are skipped. The error is the deadline.
#[cfg(test)]
pub(crate) fn page_blocks(
    runs: &[TextRun],
    body: f64,
    cells_left: &mut usize,
    context: &Context,
) -> Result<Vec<Block>> {
    page_blocks_filtered(runs, None, body, cells_left, context)
}

/// Returns the blocks of one untagged page after skipping any run indices in
/// `ignored` and segmenting multi-column regions into reading order.
pub(crate) fn page_blocks_filtered(
    runs: &[TextRun],
    ignored: Option<&std::collections::HashSet<usize>>,
    body: f64,
    cells_left: &mut usize,
    context: &Context,
) -> Result<Vec<Block>> {
    context.check_deadline()?;
    let active: Vec<&TextRun> = runs
        .iter()
        .enumerate()
        .filter(|(idx, run)| {
            !run.is_artifact
                && !run.text.trim().is_empty()
                && !ignored.is_some_and(|set| set.contains(idx))
        })
        .map(|(_, run)| run)
        .collect();
    if active.is_empty() {
        return Ok(Vec::new());
    }
    let rtl = is_mostly_rtl(&active);
    let regions = segment_regions(&active, body, rtl, context)?;
    let mut out = Vec::new();
    for region in &regions {
        let lines = lines_of_refs(&region.runs);
        if lines.is_empty() {
            continue;
        }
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
        out.extend(reader.blocks()?);
    }
    Ok(out)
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

    fn run(text: &str, x: f64, y: f64, width: f64, font_size: f64, bold: bool) -> TextRun {
        TextRun {
            text: text.to_owned(),
            x,
            y,
            end_x: x + width,
            font_size,
            bold,
            italic: false,
            monospace: false,
            mcid: None,
            is_artifact: false,
        }
    }

    fn flatten_block_texts(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .map(|b| weavon_core::shared::stringify_blocks(std::slice::from_ref(b)).into_string())
            .collect()
    }

    /// Kendall rank correlation coefficient tau between ground-truth order and
    /// recovered order of block identifiers.
    fn kendall_tau(expected: &[&str], recovered: &[String]) -> f64 {
        let positions: Vec<usize> = expected
            .iter()
            .filter_map(|needle| recovered.iter().position(|h| h.contains(needle)))
            .collect();
        let n = positions.len();
        if n < 2 {
            return 0.0;
        }
        let mut concordant = 0i64;
        let mut discordant = 0i64;
        for i in 0..n {
            for j in (i + 1)..n {
                if positions[i] < positions[j] {
                    concordant += 1;
                } else {
                    discordant += 1;
                }
            }
        }
        let pairs = (n * (n - 1) / 2) as f64;
        (concordant - discordant) as f64 / pairs
    }

    #[test]
    fn two_column_academic_paper_reads_title_left_column_then_right_column() {
        let ctx = Context::pure();
        let mut runs = Vec::new();
        // Full-width title & abstract crossing the center gutter (x = 72..540).
        runs.push(run(
            "Fast Document Layout Analysis in Two Columns",
            72.0,
            730.0,
            460.0,
            18.0,
            true,
        ));
        runs.push(run(
            "Abstract: We evaluate recursive XY-cut column recovery on born-digital papers.",
            72.0,
            700.0,
            465.0,
            10.0,
            false,
        ));

        // Left column (x = 72..292, width = 220 pt) — 8 prose lines.
        let left_lines = [
            ("1. Introduction", true, 12.0, 650.0),
            (
                "LEFT-A Academic papers place dense prose across two parallel columns.",
                false,
                10.0,
                634.0,
            ),
            (
                "Reading top to bottom across the whole page interleaves unrelated sentences.",
                false,
                10.0,
                620.0,
            ),
            (
                "A clean vertical whitespace gutter separates the left and right columns.",
                false,
                10.0,
                606.0,
            ),
            ("2. Method", true, 12.0, 576.0),
            (
                "LEFT-B Recursive XY-cut isolates full-width headers from column bands.",
                false,
                10.0,
                560.0,
            ),
            (
                "Each band splits along gutters wider than one point two body sizes.",
                false,
                10.0,
                546.0,
            ),
            (
                "Column regions then flow into standard block recovery in reading order.",
                false,
                10.0,
                532.0,
            ),
        ];
        for (text, bold, size, y) in left_lines {
            runs.push(run(text, 72.0, y, 218.0, size, bold));
        }

        // Right column (x = 316..536, width = 220 pt, gutter = 24 pt >= 1.2 * 10).
        let right_lines = [
            ("3. Evaluation", true, 12.0, 650.0),
            (
                "RIGHT-A We compare recovered block order against tagged structure trees.",
                false,
                10.0,
                634.0,
            ),
            (
                "Kendall rank correlation measures agreement across every pair of blocks.",
                false,
                10.0,
                620.0,
            ),
            (
                "Papers with mixed full-width abstracts and two columns stay strictly ordered.",
                false,
                10.0,
                606.0,
            ),
            ("4. Conclusion", true, 12.0, 576.0),
            (
                "RIGHT-B Multi-column layout recovery avoids interleaving across gutters.",
                false,
                10.0,
                560.0,
            ),
            (
                "It keeps short tables intact while reordering genuine prose columns cleanly.",
                false,
                10.0,
                546.0,
            ),
            (
                "This achieves exact reading order for born-digital academic manuscripts.",
                false,
                10.0,
                532.0,
            ),
        ];
        for (text, bold, size, y) in right_lines {
            runs.push(run(text, 316.0, y, 218.0, size, bold));
        }

        // Full-width small-print footnote below both columns.
        runs.push(run(
            "FOOTNOTE-1 Correspondence to authors at example.org across the full page width.",
            72.0,
            480.0,
            440.0,
            8.0,
            false,
        ));

        let mut cells_left = 10_000;
        let blocks = page_blocks(&runs, 10.0, &mut cells_left, &ctx).expect("layout");
        let texts = flatten_block_texts(&blocks);
        let expected = [
            "Fast Document Layout",
            "Abstract:",
            "1. Introduction",
            "LEFT-A",
            "2. Method",
            "LEFT-B",
            "3. Evaluation",
            "RIGHT-A",
            "4. Conclusion",
            "RIGHT-B",
            "FOOTNOTE-1",
        ];
        let tau = kendall_tau(&expected, &texts);
        assert!(
            tau >= 0.99,
            "expected Kendall tau >= 0.99, got {tau}; blocks={texts:?}"
        );
    }

    #[test]
    fn rtl_two_column_page_reads_right_column_before_left_column() {
        let ctx = Context::pure();
        let mut runs = Vec::new();
        for (i, y) in [680.0, 666.0, 652.0, 638.0].into_iter().enumerate() {
            runs.push(run(
                &format!("العمود الايمن السطر رقم {i} من النص العربي المتصل في هذه الفقرة"),
                316.0,
                y,
                220.0,
                10.0,
                false,
            ));
            runs.push(run(
                &format!("العمود الايسر السطر رقم {i} من النص العربي الثاني بعد العمود الاول"),
                72.0,
                y,
                220.0,
                10.0,
                false,
            ));
        }
        let mut cells_left = 10_000;
        let blocks = page_blocks(&runs, 10.0, &mut cells_left, &ctx).expect("layout");
        let texts = flatten_block_texts(&blocks);
        let pos_right = texts
            .iter()
            .position(|t| t.contains("الايمن"))
            .expect("right col");
        let pos_left = texts
            .iter()
            .position(|t| t.contains("الايسر"))
            .expect("left col");
        assert!(
            pos_right < pos_left,
            "RTL must read right column first: {texts:?}"
        );
    }

    #[test]
    fn three_column_newsletter_reads_left_middle_right() {
        let ctx = Context::pure();
        let mut runs = Vec::new();
        for (col_idx, (tag, x)) in [("COL1", 40.0), ("COL2", 220.0), ("COL3", 400.0)]
            .into_iter()
            .enumerate()
        {
            for (line_idx, y) in [680.0, 666.0, 652.0, 638.0].into_iter().enumerate() {
                runs.push(run(
                    &format!("{tag} line {line_idx} newsletter column {col_idx} prose words here"),
                    x,
                    y,
                    150.0,
                    10.0,
                    false,
                ));
            }
        }
        let mut cells_left = 10_000;
        let blocks = page_blocks(&runs, 10.0, &mut cells_left, &ctx).expect("layout");
        let texts = flatten_block_texts(&blocks);
        assert!(kendall_tau(&["COL1", "COL2", "COL3"], &texts) >= 0.99);
    }

    #[test]
    fn narrow_two_column_table_stays_a_table_and_is_not_column_split() {
        let ctx = Context::pure();
        let runs = vec![
            run("Name", 72.0, 700.0, 30.0, 10.0, true),
            run("Value", 220.0, 700.0, 32.0, 10.0, true),
            run("Alpha", 72.0, 684.0, 30.0, 10.0, false),
            run("10", 220.0, 684.0, 14.0, 10.0, false),
            run("Beta", 72.0, 668.0, 26.0, 10.0, false),
            run("20", 220.0, 668.0, 14.0, 10.0, false),
        ];
        let mut cells_left = 10_000;
        let blocks = page_blocks(&runs, 10.0, &mut cells_left, &ctx).expect("layout");
        assert!(
            matches!(blocks.as_slice(), [Block::Table(_)]),
            "expected a single Table block, got {blocks:?}"
        );
    }

    #[test]
    fn h5_two_columns_with_a_small_table_in_the_left_column_do_not_interleave() {
        let ctx = Context::pure();
        let mut runs = Vec::new();
        let prose = |tag: &str, i: usize| {
            format!("{tag}-{i} Prose of this column continues with several plain words here.")
        };
        // Both columns: three prose lines, then a paragraph gap. Below the
        // gap, the left column has a narrow 2 x 2 table and the right column
        // has three more prose lines.
        for (i, y) in [700.0, 686.0, 672.0].into_iter().enumerate() {
            runs.push(run(&prose("LEFT", i), 72.0, y, 218.0, 10.0, false));
        }
        runs.push(run("Key", 72.0, 640.0, 18.0, 10.0, true));
        runs.push(run("Value", 120.0, 640.0, 26.0, 10.0, true));
        runs.push(run("Alpha", 72.0, 626.0, 26.0, 10.0, false));
        runs.push(run("42", 120.0, 626.0, 12.0, 10.0, false));
        for (i, y) in [700.0, 686.0, 672.0, 640.0, 626.0, 612.0]
            .into_iter()
            .enumerate()
        {
            runs.push(run(&prose("RIGHT", i), 316.0, y, 218.0, 10.0, false));
        }
        let mut cells_left = 10_000;
        let blocks = page_blocks(&runs, 10.0, &mut cells_left, &ctx).expect("layout");
        let texts = flatten_block_texts(&blocks);
        let joined = texts.join(" | ");
        let first_right = joined.find("RIGHT-").expect("right text");
        for left in ["LEFT-0", "LEFT-2", "Key", "Alpha", "42"] {
            let at = joined.find(left).expect("left text");
            assert!(
                at < first_right,
                "the left column, table included, must read before the right column: {texts:?}"
            );
        }
        assert!(joined.find("LEFT-2").unwrap() < joined.find("Key").unwrap());
    }

    #[test]
    fn aligned_cjk_prose_columns_split() {
        let ctx = Context::pure();
        let mut runs = Vec::new();
        for (i, y) in [700.0, 686.0, 672.0, 658.0].into_iter().enumerate() {
            runs.push(run(
                &format!("左欄{i}これは日本語の段落で空白のない文章が続きます"),
                72.0,
                y,
                218.0,
                10.0,
                false,
            ));
            runs.push(run(
                &format!("右栏{i}这是中文段落没有空格的连续文字内容"),
                316.0,
                y,
                218.0,
                10.0,
                false,
            ));
        }
        let mut cells_left = 10_000;
        let blocks = page_blocks(&runs, 10.0, &mut cells_left, &ctx).expect("layout");
        let texts = flatten_block_texts(&blocks);
        let joined = texts.join(" | ");
        let last_left = joined.rfind("左欄").expect("left text");
        let first_right = joined.find("右栏").expect("right text");
        assert!(
            last_left < first_right,
            "the left column must read before the right column: {texts:?}"
        );
        assert!(!blocks.iter().any(|block| matches!(block, Block::Table(_))));
    }

    #[test]
    fn running_headers_and_footers_repeat_across_three_pages_and_are_ignored() {
        let pages: Vec<PageContent> = (1..=4)
            .map(|p| PageContent {
                runs: vec![
                    run("Journal of Testing Systems", 72.0, 760.0, 160.0, 9.0, false),
                    run(
                        &format!("Body content unique to page {p}."),
                        72.0,
                        500.0,
                        200.0,
                        10.0,
                        false,
                    ),
                    run(&format!("Page {p}"), 280.0, 36.0, 40.0, 9.0, false),
                ],
                ..PageContent::default()
            })
            .collect();
        let heights = vec![792.0; 4];
        let ignored = running_header_footer_runs(&pages, &heights, 10.0);
        for set in &ignored {
            assert!(set.contains(&0), "running header should be ignored");
            assert!(!set.contains(&1), "body text must be kept");
            assert!(set.contains(&2), "running footer should be ignored");
        }
    }
}
