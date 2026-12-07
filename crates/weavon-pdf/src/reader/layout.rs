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

use weavon_ast::SortCold as _;
use weavon_ast::{Attr, Block, Inline, ListAttributes, ListNumberDelim, ListNumberStyle};
use weavon_core::Context;
use weavon_core::shared::str_from;

use crate::PdfResult as Result;

use super::content::{PageContent, PageGraphic, PageRule, TextRun};
use super::footnotes::{
    FootnoteEntry, attach_footnotes, is_caption_text, pair_captions, parse_footnotes,
    split_footnote_lines,
};
use super::tables::{TableScan, extract_ruled_tables, ruled_table_bboxes, scan_whitespace_table};
use super::tags::tighten;
use super::text::{Ignore, assemble_with_scripts};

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

/// One recovered block together with its bounding box `[x0, y0, x1, y1]`.
pub(crate) struct PositionedBlock {
    /// The recovered Pandoc block.
    pub(crate) block: Block,
    /// Bounding box `[x0, y0, x1, y1]` in PDF user space (y increases upward).
    pub(crate) bbox: [f64; 4],
}

/// One segmented region of text runs in reading order.
pub(crate) struct Region<'r> {
    /// Bounding box `[x0, y0, x1, y1]` in PDF user space (y increases upward).
    #[allow(dead_code)]
    pub(crate) bbox: [f64; 4],
    /// Text runs belonging to this region.
    pub(crate) runs: Vec<&'r TextRun>,
    /// Semantic kind of this region.
    pub(crate) kind: RegionKind,
}

/// Identifies text run indices on each page that belong to repeated running
/// headers or footers across documents with 3 or more pages.
pub(crate) fn running_header_footer_runs(
    contents: &[PageContent],
    page_boxes: &[[f64; 4]],
    body: f64,
) -> Vec<Vec<usize>> {
    let page_count = contents.len();
    let mut ignored: Vec<Vec<usize>> = (0..page_count).map(|_| Vec::new()).collect();
    if page_count < 3 {
        return ignored;
    }

    // Group lines near top 12% or bottom 12% of each page by (band, y_bucket, normalized_text).
    type Key = (u8, i32, String);
    let mut occurrences: Vec<(Key, (usize, Vec<usize>))> = Vec::new();
    let bucket_size = (body * 0.9).max(6.0);

    for (page_idx, content) in contents.iter().enumerate() {
        let [_, box_y0, _, box_y1] = page_boxes
            .get(page_idx)
            .copied()
            .unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let y_min = box_y0.min(box_y1);
        let height = (box_y1 - box_y0).abs().max(1.0);

        let mut indexed: Vec<(usize, &TextRun)> = content
            .runs
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.is_artifact && !r.text.trim().is_empty())
            .collect();
        indexed.sort_cold_by(|a, b| b.1.y.total_cmp(&a.1.y).then(a.1.x.total_cmp(&b.1.x)));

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

        let top_cut = y_min + height * 0.88;
        let outer_top_cut = y_min + height * 0.93;
        let bot_cut = y_min + height * 0.12;
        let outer_bot_cut = y_min + height * 0.07;
        let line_ys: Vec<f64> = line_groups.iter().map(|(y, _, _)| *y).collect();
        let line_count = line_ys.len();
        for (line_idx, (y, size, mut group)) in line_groups.into_iter().enumerate() {
            // Never strip heading-sized lines or first-page titles.
            if size > body * 1.15 || (page_idx == 0 && size > body * 1.10) {
                continue;
            }
            let band = if y >= top_cut {
                1u8
            } else if y <= bot_cut {
                2u8
            } else {
                continue;
            };
            group.sort_cold_by(|a, b| a.1.x.total_cmp(&b.1.x));
            let text: String = group
                .iter()
                .map(|(_, r)| r.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let norm = normalize_running_text(&text);
            if norm.is_empty() || norm.chars().count() > 140 {
                continue;
            }
            // Be conservative about body-sized multi-word lines inside the inner
            // top/bottom bands (e.g. normal 1-inch body text starting at y = 720):
            // require either smaller-than-body font, outer margin position, a clear
            // vertical gap separating the outermost line from body text, or a pure
            // page-number line.
            let smaller_font = size <= body * 0.94;
            let page_num_only = is_running_page_number_only(&norm);
            if !smaller_font && !page_num_only {
                let is_margin_separated = if band == 1 {
                    let in_outer = y >= outer_top_cut;
                    let gap_below = line_ys.get(line_idx + 1).map(|next_y| y - next_y);
                    in_outer || (line_idx == 0 && gap_below.is_none_or(|g| g >= 1.8 * body))
                } else {
                    let in_outer = y <= outer_bot_cut;
                    let gap_above = line_idx
                        .checked_sub(1)
                        .and_then(|prev| line_ys.get(prev))
                        .map(|prev_y| prev_y - y);
                    in_outer
                        || (line_idx + 1 == line_count && gap_above.is_none_or(|g| g >= 1.8 * body))
                };
                if !is_margin_separated {
                    continue;
                }
            }
            let rel_y = y - y_min;
            let y_bucket = (rel_y / bucket_size).round() as i32;
            let run_indices: Vec<usize> = group.into_iter().map(|(idx, _)| idx).collect();
            occurrences.push(((band, y_bucket, norm), (page_idx, run_indices)));
        }
    }

    occurrences.sort_cold_by(|a, b| a.0.cmp(&b.0));
    let min_pages = 3usize.max((page_count * 6).div_ceil(10));
    let mut start = 0;
    while let Some(first_occ) = occurrences.get(start) {
        let mut end = start + 1;
        while occurrences.get(end).is_some_and(|o| o.0 == first_occ.0) {
            end += 1;
        }
        let entries = occurrences.get(start..end).unwrap_or(&[]);
        start = end;
        let mut distinct_pages: Vec<usize> = Vec::new();
        for (_, (page_idx, _)) in entries {
            if !distinct_pages.contains(page_idx) {
                distinct_pages.push(*page_idx);
            }
        }
        let standard_match = distinct_pages.len() >= min_pages;
        // On a 3-page paper whose title page (page 0) omits the running header,
        // pages 1 and 2 carry the identical margin line.
        let title_page_omit =
            page_count == 3 && distinct_pages.len() == 2 && !distinct_pages.contains(&0);
        // Alternating verso/recto headers on 6+ page documents (all even or all odd).
        let alternating = page_count >= 6
            && distinct_pages.len() >= 3
            && distinct_pages.len() * 2 >= page_count.saturating_sub(2)
            && (distinct_pages.iter().all(|p| p % 2 == 0)
                || distinct_pages.iter().all(|p| p % 2 == 1));
        if standard_match || title_page_omit || alternating {
            for (_, (page_idx, run_indices)) in entries {
                if let Some(page_ign) = ignored.get_mut(*page_idx) {
                    for &r in run_indices {
                        if !page_ign.contains(&r) {
                            page_ign.push(r);
                        }
                    }
                }
            }
        }
    }
    ignored
}

/// Returns `true` when `token` (already lowercase ASCII) is a valid canonical
/// Roman numeral in `1..=3999`.
fn is_roman_numeral(token: &str) -> bool {
    if token.is_empty() || token.len() > 12 {
        return false;
    }
    let bytes = token.as_bytes();
    if !bytes
        .iter()
        .all(|&b| matches!(b, b'i' | b'v' | b'x' | b'l' | b'c' | b'd' | b'm'))
    {
        return false;
    }
    let mut i = 0usize;
    let mut consume = |patterns: &str| {
        let rest = bytes.get(i..).unwrap_or(&[]);
        for pat in patterns.split(' ') {
            if rest.starts_with(pat.as_bytes()) {
                i += pat.len();
                return;
            }
        }
    };
    consume("mmm mm m");
    consume("cm dccc dcc dc d cd ccc cc c");
    consume("xc lxxx lxx lx l xl xxx xx x");
    consume("ix viii vii vi v iv iii ii i");
    i == bytes.len()
}

/// Returns `true` when `norm` (output of [`normalize_running_text`]) is solely
/// a page-number indicator (such as `#`, `- # -`, `page #`, `p. #`, or `# / #`).
fn is_running_page_number_only(norm: &str) -> bool {
    let mut saw_hash = false;
    for tok in norm.split(' ') {
        let stripped = tok.trim_matches(|c: char| {
            matches!(c, '-' | '–' | '—' | '|' | '/' | '(' | ')' | '[' | ']' | '.')
        });
        if stripped == "#" {
            saw_hash = true;
        } else if stripped.is_empty() || matches!(tok, "page" | "p." | "pp." | "of") {
            continue;
        } else {
            return false;
        }
    }
    saw_hash
}

/// Normalizes running header/footer text so page numbers match across pages:
/// contiguous digit runs and standalone or `page`/`p.`-prefixed Roman numeral
/// page numbers normalize to `#`, and whitespace is collapsed.
fn normalize_running_text(text: &str) -> String {
    let mut collapsed = String::with_capacity(text.len());
    let mut prev_space = true;
    let mut prev_digit = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                collapsed.push(' ');
                prev_space = true;
            }
            prev_digit = false;
        } else if ch.is_ascii_digit() {
            if !prev_digit {
                collapsed.push('#');
                prev_digit = true;
            }
            prev_space = false;
        } else {
            collapsed.push(ch.to_ascii_lowercase());
            prev_space = false;
            prev_digit = false;
        }
    }
    let collapsed = collapsed.trim_end();
    if collapsed.is_empty() {
        return String::new();
    }
    // Tokenize on whitespace to normalize Roman numeral page numbers ONLY when
    // the token is a standalone margin numeral (possibly wrapped in separator
    // punctuation like `- iv -`) or directly follows a page-number prefix
    // (`page`, `p.`, `pp.`). Never collapse Roman suffixes on body lines like
    // `Treatment group I / II / III`.
    let tokens: Vec<&str> = collapsed.split(' ').collect();
    let total = tokens.len();
    let is_sep_token =
        |t: &str| !t.is_empty() && t.chars().all(|c| matches!(c, '-' | '–' | '—' | '|' | '/'));
    let mut out = Vec::with_capacity(total);
    for (idx, &tok) in tokens.iter().enumerate() {
        let stripped = tok.trim_matches(|c: char| {
            matches!(c, '-' | '–' | '—' | '|' | '/' | '(' | ')' | '[' | ']' | '.')
        });
        let standalone_roman_line = tokens
            .iter()
            .enumerate()
            .all(|(j, t)| j == idx || is_sep_token(t));
        let prev = idx.checked_sub(1).and_then(|p| tokens.get(p)).copied();
        let prev_is_page_prefix = matches!(prev, Some("page" | "p." | "pp."));
        let prev_is_sep = prev.is_some_and(is_sep_token);
        if !stripped.is_empty()
            && is_roman_numeral(stripped)
            && (standalone_roman_line || prev_is_page_prefix || prev_is_sep)
        {
            out.push(tok.replacen(stripped, "#", 1));
        } else {
            out.push(tok.to_owned());
        }
    }
    out.join(" ")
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
pub(crate) fn runs_bbox(runs: &[&TextRun]) -> [f64; 4] {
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

/// Groups borrowed runs into baseline-sorted lines, keeping raised small-font
/// superscript runs attached to their host baseline instead of splitting them
/// into separate lines.
pub(crate) fn lines_of_refs<'r>(runs: &[&'r TextRun]) -> Vec<Line<'r>> {
    let mut sorted: Vec<&'r TextRun> = runs
        .iter()
        .copied()
        .filter(|run| !run.is_artifact && !run.text.trim().is_empty())
        .collect();
    sorted.sort_cold_by(|a, b| b.y.total_cmp(&a.y).then(a.x.total_cmp(&b.x)));
    let mut lines: Vec<Line<'r>> = Vec::new();
    for run in sorted {
        match lines.last_mut() {
            Some(line) if (line.y - run.y).abs() <= 0.4 * line.size.max(run.font_size).max(0.1) => {
                line.runs.push(run);
                if run.font_size > line.size * 1.12 {
                    // Dominant body run arrived after a raised superscript run.
                    line.y = run.y;
                    line.size = run.font_size;
                } else {
                    line.size = line.size.max(run.font_size);
                }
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

    // Merge orphaned tiny superscript lines into the body line directly beneath
    // them (for example when a superscript footnote marker rises > 0.4 * size).
    let mut merged: Vec<Line<'r>> = Vec::with_capacity(lines.len());
    let mut i = 0usize;
    while let Some(upper) = lines.get(i) {
        if let Some(lower) = lines.get(i + 1) {
            let upper_chars: usize = upper
                .runs
                .iter()
                .map(|r| r.text.trim().chars().count())
                .sum();
            let all_small = upper.runs.len() <= 3
                && upper_chars > 0
                && upper_chars <= 6
                && upper.runs.iter().all(|r| r.font_size <= 0.85 * lower.size);
            let dy = upper.y - lower.y;
            let lower_x0 = lower.runs.iter().map(|r| r.x).fold(f64::INFINITY, f64::min);
            let lower_x1 = lower
                .runs
                .iter()
                .map(|r| r.end_x.max(r.x))
                .fold(f64::NEG_INFINITY, f64::max);
            let within_x = upper
                .runs
                .iter()
                .all(|r| r.x >= lower_x0 - lower.size && r.end_x <= lower_x1 + 2.0 * lower.size);
            if all_small && dy > 0.08 * lower.size && dy <= 0.90 * lower.size && within_x {
                let mut combined = lower.runs.clone();
                combined.extend(upper.runs.iter().copied());
                merged.push(Line {
                    runs: combined,
                    y: lower.y,
                    x0: lower.x0,
                    size: lower.size,
                    spans: Vec::new(),
                });
                i += 2;
                continue;
            }
        }
        merged.push(Line {
            runs: upper.runs.clone(),
            y: upper.y,
            x0: upper.x0,
            size: upper.size,
            spans: Vec::new(),
        });
        i += 1;
    }

    for line in &mut merged {
        line.runs.sort_cold_by(|a, b| a.x.total_cmp(&b.x));
        // Anchor baseline y to the dominant non-superscript runs of the line.
        let max_size = line.runs.iter().map(|r| r.font_size).fold(0.0f64, f64::max);
        if max_size > 0.0 {
            line.size = max_size;
            let mut best_len = 0usize;
            for r in &line.runs {
                if r.font_size >= max_size * 0.90 {
                    let len = r.text.trim().chars().count();
                    if len > best_len {
                        best_len = len;
                        line.y = r.y;
                    }
                }
            }
        }
        line.x0 = line.runs.first().map_or(0.0, |r| r.x);
        let mut start = 0;
        for (offset, pair) in line.runs.windows(2).enumerate() {
            let [prev, cur] = *pair else {
                continue;
            };
            let index = offset + 1;
            let gap = cur.x - prev.end_x;
            if gap >= COLUMN_GAP * line.size {
                line.spans.push(start..index);
                start = index;
            }
        }
        line.spans.push(start..line.runs.len());
        // Reorder any un-normalized visual-order RTL spans (for example runs
        // emitted out of stream order on an untagged page) into logical order
        // while keeping contiguous LTR sub-sequences forward.
        for span in &line.spans {
            if let Some(slice) = line.runs.get_mut(span.clone())
                && slice.len() >= 2
                && slice
                    .iter()
                    .any(|r| r.text.chars().any(super::content::is_strong_rtl))
                && !slice.iter().all(|r| r.rtl_ordered)
                && super::content::segment_is_rtl_base(slice, [0.0; 4], false)
            {
                let groups = super::content::rtl_visual_groups(slice);
                let mut reordered = Vec::with_capacity(slice.len());
                for group in groups.into_iter().rev() {
                    reordered.extend_from_slice(&slice[group]);
                }
                slice.copy_from_slice(&reordered);
            }
        }
    }
    merged
}

/// Computes the median vertical pitch between consecutive lines.
pub(crate) fn median_line_pitch(lines: &[Line<'_>], body: f64) -> f64 {
    let mut deltas: Vec<f64> = lines
        .windows(2)
        .filter_map(|pair| match pair {
            [a, b] => Some(a.y - b.y),
            _ => None,
        })
        .filter(|delta| *delta > 0.2 * body && *delta < 3.0 * body)
        .collect();
    if deltas.is_empty() {
        return 1.2 * body;
    }
    deltas.sort_cold_by(f64::total_cmp);
    deltas.get(deltas.len() / 2).copied().unwrap_or(1.2 * body)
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

/// Returns the subset of ruled table bounding boxes that actually contain at
/// least two runs from `runs`.
fn active_ruled_tables(runs: &[&TextRun], table_boxes: &[[f64; 4]]) -> Vec<[f64; 4]> {
    if table_boxes.is_empty() || runs.len() < 2 {
        return Vec::new();
    }
    table_boxes
        .iter()
        .copied()
        .filter(|tb| {
            runs.iter()
                .filter(|r| {
                    let cx = (r.x + r.end_x) * 0.5;
                    let cy = r.y + 0.35 * r.font_size;
                    cx >= tb[0] - 3.0 && cx <= tb[2] + 3.0 && cy >= tb[1] - 3.0 && cy <= tb[3] + 3.0
                })
                .take(2)
                .count()
                >= 2
        })
        .collect()
}

/// Returns `true` when `line` lies inside ruled table bounding box `tb`.
fn line_in_ruled_table(line: &Line<'_>, tb: [f64; 4]) -> bool {
    let cy = line.y + 0.35 * line.size;
    if cy < tb[1] - 3.0 || cy > tb[3] + 3.0 {
        return false;
    }
    let lx0 = line.runs.first().map_or(0.0, |r| r.x);
    let lx1 = line.runs.last().map_or(0.0, |r| r.end_x.max(r.x));
    lx0 >= tb[0] - 6.0 && lx1 <= tb[2] + 6.0
}

/// Finds a clean vertical whitespace gutter (`>= 1.2 * body` wide) across `runs`
/// with zero runs straddling it and no active ruled table spanning across it.
/// Returns the cut X coordinate if it passes the prose-column check.
fn find_vertical_cut(runs: &[&TextRun], table_boxes: &[[f64; 4]], body: f64) -> Option<f64> {
    if runs.len() < 4 {
        return None;
    }
    let min_gutter = MIN_GUTTER_BODY_MULT * body.max(1.0);
    // Sweep X intervals of all runs to find maximal empty gaps.
    let mut intervals: Vec<(f64, f64)> =
        runs.iter().map(|r| (r.x, r.end_x.max(r.x + 0.1))).collect();
    intervals.sort_cold_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));

    let &(_, mut cur_end) = intervals.first()?;
    let mut candidates: Vec<(f64, f64)> = Vec::new(); // (gap_width, cut_x)
    for (x0, x1) in intervals.into_iter().skip(1) {
        let gap = x0 - cur_end;
        if gap >= min_gutter {
            let cut_x = (cur_end + x0) * 0.5;
            candidates.push((gap, cut_x));
        }
        cur_end = cur_end.max(x1);
    }
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_cold_by(|a, b| b.0.total_cmp(&a.0));
    let active_tables = active_ruled_tables(runs, table_boxes);

    for (_, cut_x) in candidates {
        // Never slice vertically through an active ruled table grid.
        if active_tables
            .iter()
            .any(|tb| tb[0] < cut_x - 2.0 && tb[2] > cut_x + 2.0)
        {
            continue;
        }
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
            return Some(cut_x);
        }
    }
    None
}

/// Detects a primary vertical gutter that covers `>= 35%` of the region height
/// even when full-width lines (titles, abstracts, figures), wide graphics, or
/// full-width ruled tables cross it above, between, or below column zones.
/// Returns horizontal bands in top-to-bottom order separating full-width bands
/// from column bands.
fn find_spanning_band_split<'r>(
    runs: &[&'r TextRun],
    lines: &[Line<'r>],
    graphics: &[PageGraphic],
    table_boxes: &[[f64; 4]],
    media_box: [f64; 4],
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
                    let bucket = ((norm * BUCKETS as f64) as usize).min(BUCKETS - 1);
                    if let (Some(v), Some(s)) = (votes.get_mut(bucket), sum_x.get_mut(bucket)) {
                        *v += 1;
                        *s += mid;
                    }
                }
            }
        }
    }
    let mut ranked: Vec<(usize, f64)> = votes
        .iter()
        .zip(&sum_x)
        .filter(|(count, _)| **count >= 2)
        .map(|(count, sx)| (*count, sx / (*count as f64)))
        .collect();
    if ranked.is_empty() {
        return None;
    }
    ranked.sort_cold_by_key(|a| std::cmp::Reverse(a.0));
    ranked.truncate(4);

    let full_w = (media_box[2] - media_box[0]).abs().max(page_w);
    let full_h = (media_box[3] - media_box[1]).abs().max(page_h);
    let active_tables = active_ruled_tables(runs, table_boxes);

    let mut best_cut: Option<(f64, usize)> = None;
    for (_, cut_x) in ranked {
        // Check how many lines have NO run crossing `cut_x` (with half-gutter margin)
        // and are not part of a ruled table spanning `cut_x`.
        let half = min_gutter * 0.5;
        let spanning_tables: Vec<[f64; 4]> = active_tables
            .iter()
            .copied()
            .filter(|tb| tb[0] < cut_x - 2.0 && tb[2] > cut_x + 2.0)
            .collect();
        let mut clear_y_min = f64::INFINITY;
        let mut clear_y_max = f64::NEG_INFINITY;
        let mut clear_lines = 0usize;
        let mut spanning_lines = 0usize;
        for line in lines {
            let crosses = line
                .runs
                .iter()
                .any(|r| r.x < cut_x + half && r.end_x > cut_x - half)
                || spanning_tables
                    .iter()
                    .any(|&tb| line_in_ruled_table(line, tb));
            if crosses {
                spanning_lines += 1;
            } else {
                clear_lines += 1;
                clear_y_min = clear_y_min.min(line.y);
                clear_y_max = clear_y_max.max(line.y + line.size);
            }
        }
        let spanning_graphic = graphics.iter().any(|g| {
            let gw = g.bbox[2] - g.bbox[0];
            let gh = g.bbox[3] - g.bbox[1];
            !(gw >= 0.90 * full_w && gh >= 0.90 * full_h)
                && g.bbox[0] < cut_x - half
                && g.bbox[2] > cut_x + half
                && g.bbox[1] > bbox[1]
                && g.bbox[3] < bbox[3]
        });
        if (spanning_lines == 0 && !spanning_graphic) || clear_lines < 4 {
            continue;
        }
        let clear_frac = (clear_y_max - clear_y_min).max(0.0) / page_h;
        if clear_frac >= 0.35 && best_cut.is_none_or(|(_, best_count)| clear_lines > best_count) {
            best_cut = Some((cut_x, clear_lines));
        }
    }

    let (cut_x, _) = best_cut?;
    let half = min_gutter * 0.5;
    let spanning_tables: Vec<[f64; 4]> = active_tables
        .iter()
        .copied()
        .filter(|tb| tb[0] < cut_x - 2.0 && tb[2] > cut_x + 2.0)
        .collect();
    // Collect Y intervals of full-width non-background graphics crossing `cut_x`.
    let graphic_barriers: Vec<(f64, f64)> = graphics
        .iter()
        .filter(|g| {
            let gw = g.bbox[2] - g.bbox[0];
            let gh = g.bbox[3] - g.bbox[1];
            !(gw >= 0.90 * full_w && gh >= 0.90 * full_h)
                && g.bbox[0] < cut_x - half
                && g.bbox[2] > cut_x + half
        })
        .map(|g| (g.bbox[1], g.bbox[3]))
        .collect();

    // Partition lines in top-to-bottom order into contiguous full-width vs non-crossing bands,
    // also breaking non-crossing bands when a full-width graphic sits vertically between them.
    let mut bands: Vec<(bool, f64, Vec<&'r TextRun>)> = Vec::new();
    for line in lines {
        let crosses = line
            .runs
            .iter()
            .any(|r| r.x < cut_x + half && r.end_x > cut_x - half)
            || spanning_tables
                .iter()
                .any(|&tb| line_in_ruled_table(line, tb));
        if let Some((last_crosses, last_y, last_runs)) = bands.last_mut() {
            let graphic_between = !crosses
                && !*last_crosses
                && graphic_barriers
                    .iter()
                    .any(|&(gy0, gy1)| gy1 < *last_y && gy0 > line.y + line.size);
            if *last_crosses == crosses && !graphic_between {
                *last_y = line.y;
                last_runs.extend(line.runs.iter().copied());
                continue;
            }
        }
        bands.push((crosses, line.y, line.runs.clone()));
    }
    if bands.len() <= 1 {
        return None;
    }
    // Verify at least one non-crossing band actually splits into prose columns!
    let has_column_band = bands.iter().any(|(crosses, _, band_runs)| {
        !*crosses && find_vertical_cut(band_runs, table_boxes, body).is_some()
    });
    if !has_column_band {
        return None;
    }
    Some(bands.into_iter().map(|(_, _, r)| r).collect())
}

/// Finds a clean horizontal whitespace gap (`>= 1.5 * line_pitch`), ruled-table
/// band boundary, or footnote separator rule that splits `runs` into top and
/// bottom sub-regions when it separates a column zone from a non-column zone
/// (or a footnote block).
fn find_horizontal_cut(
    runs: &[&TextRun],
    lines: &[Line<'_>],
    rules: &[PageRule],
    table_boxes: &[[f64; 4]],
    body: f64,
) -> Option<f64> {
    if lines.len() < 3 {
        return None;
    }
    let pitch = median_line_pitch(lines, body);
    let min_gap = MIN_HORIZONTAL_GAP_MULT * pitch;
    // Precompute suffix maximum font size in O(L) to test footnote zones in O(1).
    let mut suffix_max_size = vec![0.0f64; lines.len()];
    let mut cur_max = 0.0f64;
    for (line, slot) in lines.iter().zip(&mut suffix_max_size).rev() {
        cur_max = cur_max.max(line.size);
        *slot = cur_max;
    }

    // When the whole region already has a clean prose gutter, the columns
    // continue across the gap: cut vertically into columns first so per-column
    // footnotes and small tables stay inside their own column.
    let mut whole_has_columns: Option<bool> = None;

    // Check for a horizontal footnote separator rule in the lower portion of the region.
    let bbox = runs_bbox(runs);
    let reg_h = (bbox[3] - bbox[1]).max(1.0);
    for rule in rules {
        if !rule.horizontal {
            continue;
        }
        if rule.x1 - rule.x0 < 20.0
            || rule.x1 < bbox[0] - 10.0
            || rule.x0 > bbox[2] + 10.0
            || rule.y0 > bbox[3] - 0.25 * reg_h
            || rule.y0 < bbox[1]
            || table_boxes
                .iter()
                .any(|tb| rule.y0 >= tb[1] - 2.0 && rule.y0 <= tb[3] + 2.0)
        {
            continue;
        }
        if let Some(idx) = lines.iter().position(|l| l.y < rule.y0)
            && idx >= 1
            && let Some(&smax) = suffix_max_size.get(idx)
            && smax <= body * 0.90
            && smax > 0.0
            && !*whole_has_columns
                .get_or_insert_with(|| find_vertical_cut(runs, table_boxes, body).is_some())
        {
            return Some(rule.y0);
        }
    }

    // Collect gaps >= min_gap and inspect the top 3 largest gaps, plus any
    // horizontal boundaries directly above/below an active ruled table.
    let mut gaps: Vec<(f64, usize)> = Vec::new();
    for (offset, pair) in lines.windows(2).enumerate() {
        let [prev, cur] = pair else {
            continue;
        };
        let gap = prev.y - cur.y;
        if gap >= min_gap {
            gaps.push((gap, offset + 1));
        }
    }
    gaps.sort_cold_by(|a, b| b.0.total_cmp(&a.0));
    gaps.truncate(3);
    for tb in active_ruled_tables(runs, table_boxes) {
        if let Some(first_in) = lines.iter().position(|l| line_in_ruled_table(l, tb))
            && let (Some(prev), Some(cur)) = (
                first_in.checked_sub(1).and_then(|i| lines.get(i)),
                lines.get(first_in),
            )
            && !gaps.iter().any(|&(_, idx)| idx == first_in)
        {
            gaps.push((prev.y - cur.y, first_in));
        }
        if let Some(last_in) = lines.iter().rposition(|l| line_in_ruled_table(l, tb))
            && let (Some(cur), Some(next)) = (lines.get(last_in), lines.get(last_in + 1))
            && !gaps.iter().any(|&(_, idx)| idx == last_in + 1)
        {
            gaps.push((cur.y - next.y, last_in + 1));
        }
    }
    if gaps.is_empty() {
        return None;
    }

    for (_, idx) in gaps {
        let (Some(prev), Some(cur), Some(&smax)) = (
            idx.checked_sub(1).and_then(|i| lines.get(i)),
            lines.get(idx),
            suffix_max_size.get(idx),
        ) else {
            continue;
        };
        let cut_y = (prev.y + cur.y) * 0.5;
        let bottom_is_footnote = smax <= body * 0.88 && smax > 0.0;
        if bottom_is_footnote
            && !*whole_has_columns
                .get_or_insert_with(|| find_vertical_cut(runs, table_boxes, body).is_some())
        {
            return Some(cut_y);
        }
        let top: Vec<&TextRun> = runs.iter().copied().filter(|r| r.y >= cut_y).collect();
        let bottom: Vec<&TextRun> = runs.iter().copied().filter(|r| r.y < cut_y).collect();
        if top.is_empty() || bottom.is_empty() {
            continue;
        }
        let top_cols = find_vertical_cut(&top, table_boxes, body).is_some();
        let bot_cols = find_vertical_cut(&bottom, table_boxes, body).is_some();
        if top_cols != bot_cols {
            let whole = *whole_has_columns
                .get_or_insert_with(|| find_vertical_cut(runs, table_boxes, body).is_some());
            // Also allow cutting a top title banner above a 3-column body even
            // when a short centered title sits inside the middle column track.
            let top_is_banner_title = !top_cols
                && bot_cols
                && idx <= 4
                && lines
                    .get(..idx)
                    .is_some_and(|s| s.iter().any(|l| l.size >= body * 1.25));
            if !whole || top_is_banner_title {
                return Some(cut_y);
            }
        }
    }
    None
}

/// Recursively segments page runs into reading-order regions via XY-cut,
/// incorporating vector rules, ruled-table boundaries, and full-width graphic
/// barriers.
pub(crate) fn segment_regions_with_layout<'r>(
    runs: &[&'r TextRun],
    rules: &[PageRule],
    graphics: &[PageGraphic],
    media_box: [f64; 4],
    body: f64,
    rtl: bool,
    context: &Context,
) -> Result<Vec<Region<'r>>> {
    let table_boxes = ruled_table_bboxes(rules, body, context)?;
    let mut out = Vec::new();
    segment_rec(
        runs,
        rules,
        graphics,
        &table_boxes,
        media_box,
        body,
        rtl,
        0,
        RegionKind::FullWidth,
        context,
        &mut out,
    )?;
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn segment_rec<'r>(
    runs: &[&'r TextRun],
    rules: &[PageRule],
    graphics: &[PageGraphic],
    table_boxes: &[[f64; 4]],
    media_box: [f64; 4],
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

    // 1. If full-width lines, ruled tables, or graphics sit above/between/below
    //    a clean vertical gutter, split into horizontal bands first so titles,
    //    abstracts, full-width ruled tables, and mid-page figures read in order.
    if let Some(bands) =
        find_spanning_band_split(runs, &lines, graphics, table_boxes, media_box, body)
    {
        for band in bands {
            segment_rec(
                &band,
                rules,
                graphics,
                table_boxes,
                media_box,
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
    if let Some(cut_y) = find_horizontal_cut(runs, &lines, rules, table_boxes, body) {
        let top: Vec<&TextRun> = runs.iter().copied().filter(|r| r.y >= cut_y).collect();
        let bottom: Vec<&TextRun> = runs.iter().copied().filter(|r| r.y < cut_y).collect();
        let bottom_kind = if bottom
            .iter()
            .all(|r| r.font_size <= body * 0.90 && r.font_size > 0.0)
        {
            RegionKind::Footnote
        } else {
            kind
        };
        segment_rec(
            &top,
            rules,
            graphics,
            table_boxes,
            media_box,
            body,
            rtl,
            depth + 1,
            kind,
            context,
            out,
        )?;
        segment_rec(
            &bottom,
            rules,
            graphics,
            table_boxes,
            media_box,
            body,
            rtl,
            depth + 1,
            bottom_kind,
            context,
            out,
        )?;
        return Ok(());
    }

    // 3. Clean vertical prose-column cut (supports 2, 3, ... columns recursively).
    if let Some(cut_x) = find_vertical_cut(runs, table_boxes, body) {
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
                rules,
                graphics,
                table_boxes,
                media_box,
                body,
                rtl,
                depth + 1,
                RegionKind::Column,
                context,
                out,
            )?;
            segment_rec(
                &left,
                rules,
                graphics,
                table_boxes,
                media_box,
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
                rules,
                graphics,
                table_boxes,
                media_box,
                body,
                rtl,
                depth + 1,
                RegionKind::Column,
                context,
                out,
            )?;
            segment_rec(
                &right,
                rules,
                graphics,
                table_boxes,
                media_box,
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
    sizes.sort_cold_by(|a, b| a.0.total_cmp(&b.0));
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
pub(crate) struct Line<'r> {
    pub(crate) runs: Vec<&'r TextRun>,
    pub(crate) y: f64,
    pub(crate) x0: f64,
    pub(crate) size: f64,
    /// The column spans: each is a range of `runs`.
    pub(crate) spans: Vec<std::ops::Range<usize>>,
}

impl<'r> Line<'r> {
    pub(crate) fn text(&self) -> String {
        self.runs
            .iter()
            .map(|run| run.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(crate) fn bold(&self) -> bool {
        self.runs
            .iter()
            .all(|run| run.bold || run.text.trim().is_empty())
    }

    pub(crate) fn monospace(&self) -> bool {
        self.runs
            .iter()
            .all(|run| run.monospace || run.text.trim().is_empty())
    }

    pub(crate) fn span_start(&self, index: usize) -> f64 {
        self.spans
            .get(index)
            .and_then(|s| self.runs.get(s.start))
            .map_or(0.0, |r| r.x)
    }

    pub(crate) fn span_end(&self, index: usize) -> f64 {
        self.spans
            .get(index)
            .and_then(|s| s.end.checked_sub(1))
            .and_then(|i| self.runs.get(i))
            .map_or(0.0, |r| r.end_x)
    }

    /// Returns `true` when `run` is a raised superscript relative to this line's
    /// dominant baseline and font size.
    pub(crate) fn is_superscript(&self, run: &TextRun) -> bool {
        let size = self.size.max(0.1);
        let rise = run.y - self.y;
        (rise > 0.12 * size && run.font_size <= 0.88 * size) || rise > 0.22 * size
    }

    /// Returns this line's runs paired with their superscript flags.
    pub(crate) fn tagged_runs(&self) -> Vec<(&'r TextRun, bool)> {
        self.runs
            .iter()
            .copied()
            .map(|run| (run, self.is_superscript(run)))
            .collect()
    }

    /// Returns the runs of column span `span_idx` paired with their superscript
    /// flags.
    pub(crate) fn tagged_span_runs(&self, span_idx: usize) -> Vec<(&'r TextRun, bool)> {
        self.spans
            .get(span_idx)
            .and_then(|s| self.runs.get(s.clone()))
            .unwrap_or(&[])
            .iter()
            .copied()
            .map(|run| (run, self.is_superscript(run)))
            .collect()
    }

    /// Bounding box `[x0, y0, x1, y1]` of this line.
    fn bbox(&self) -> [f64; 4] {
        runs_bbox(&self.runs)
    }
}

/// Computes the union bounding box of a contiguous slice of lines.
fn lines_bbox(lines: &[Line<'_>]) -> [f64; 4] {
    let mut x0 = f64::INFINITY;
    let mut y0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y1 = f64::NEG_INFINITY;
    for line in lines {
        let b = line.bbox();
        x0 = x0.min(b[0]);
        y0 = y0.min(b[1]);
        x1 = x1.max(b[2]);
        y1 = y1.max(b[3]);
    }
    if !x0.is_finite() {
        [0.0, 0.0, 0.0, 0.0]
    } else {
        [x0, y0, x1, y1]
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
    let mut rest = str_from(text, digits.len()).chars();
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
        match str_from(first, digits).chars().next() {
            Some('.' | ')') => digits + 1,
            _ => 0,
        }
    };
    first.drain(..cut);
    if first.is_empty() {
        inlines.drain(..1);
        if matches!(inlines.first(), Some(Inline::Space)) {
            inlines.drain(..1);
        }
    }
}

struct Reader<'l, 'r> {
    lines: &'l [Line<'r>],
    rules: &'l [PageRule],
    body: f64,
    /// The largest baseline distance between two lines of a paragraph.
    paragraph_gap: f64,
    cells_left: &'l mut usize,
    /// The lines before this index start no table: a scan that the cell
    /// budget refused read them.
    no_table_until: usize,
    context: &'l Context,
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
    let content = PageContent {
        runs: runs.to_vec(),
        ..PageContent::default()
    };
    page_blocks_content(
        &content,
        [0.0, 0.0, 612.0, 792.0],
        None,
        body,
        cells_left,
        context,
    )
}

/// Returns the blocks of one untagged page after skipping any run indices in
/// `ignored`, segmenting multi-column regions into reading order, recovering
/// ruled and whitespace-aligned merged-cell tables, pairing figure/table
/// captions, and reattaching footnotes.
pub(crate) fn page_blocks_content(
    content: &PageContent,
    media_box: [f64; 4],
    ignored: Option<&[usize]>,
    body: f64,
    cells_left: &mut usize,
    context: &Context,
) -> Result<Vec<Block>> {
    context.check_deadline()?;
    let active: Vec<&TextRun> = content
        .runs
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
    let regions = segment_regions_with_layout(
        &active,
        &content.rules,
        &content.graphics,
        media_box,
        body,
        rtl,
        context,
    )?;

    let mut positioned: Vec<PositionedBlock> = Vec::new();
    let mut page_footnotes: Vec<FootnoteEntry> = Vec::new();

    for region in &regions {
        let (ruled_tables, consumed) =
            extract_ruled_tables(&region.runs, &content.rules, body, cells_left, context)?;
        let remaining_runs: Vec<&TextRun> = region
            .runs
            .iter()
            .copied()
            .zip(&consumed)
            .filter_map(|(r, &used)| (!used).then_some(r))
            .collect();

        let lines = lines_of_refs(&remaining_runs);
        let (body_lines, footnote_lines) = split_footnote_lines(
            lines,
            &content.rules,
            body,
            region.kind == RegionKind::Footnote,
        );
        if !footnote_lines.is_empty() {
            page_footnotes.extend(parse_footnotes(&footnote_lines));
        }

        let mut region_blocks: Vec<PositionedBlock> = Vec::new();
        if !body_lines.is_empty() {
            let mut deltas: Vec<f64> = body_lines
                .windows(2)
                .filter_map(|pair| match pair {
                    [a, b] => Some(a.y - b.y),
                    _ => None,
                })
                .filter(|delta| *delta > 0.0 && *delta < 3.0 * body)
                .collect();
            deltas.sort_cold_by(f64::total_cmp);
            let median = deltas.get(deltas.len() / 2).copied();
            let paragraph_gap = match median {
                Some(median) => (1.3 * median).min(1.55 * body).max(1.1 * body),
                None => 1.55 * body,
            };
            let mut reader = Reader {
                lines: &body_lines,
                rules: &content.rules,
                body,
                paragraph_gap,
                cells_left,
                no_table_until: 0,
                context,
            };
            region_blocks = reader.blocks()?;
        }

        if !ruled_tables.is_empty() {
            for rt in ruled_tables {
                region_blocks.push(PositionedBlock {
                    block: rt.block,
                    bbox: rt.bbox,
                });
            }
            // Keep blocks inside this single column/band in strict top-to-bottom order.
            region_blocks.sort_cold_by(|a, b| b.bbox[3].total_cmp(&a.bbox[3]));
        }
        positioned.extend(region_blocks);
    }

    // Pair nearby `Table N:` captions and `Figure N:` / `Fig. N.` captions with
    // extracted tables and image/graphic bounding boxes.
    pair_captions(&mut positioned, &content.graphics, media_box, body);

    let mut out: Vec<Block> = positioned.into_iter().map(|pb| pb.block).collect();
    // Reattach footnotes to matching inline references on the page as Inline::Note.
    attach_footnotes(&mut out, page_footnotes);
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
        if text.chars().count() > 200 || marker(&text).is_some() || is_caption_text(&text) {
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

    fn blocks(&mut self) -> Result<Vec<PositionedBlock>> {
        let mut out = Vec::new();
        let mut index = 0;
        let mut steps = 0usize;
        while index < self.lines.len() {
            steps += 1;
            if steps.is_multiple_of(1024) {
                self.context.check_deadline()?;
            }
            if index >= self.no_table_until {
                match scan_whitespace_table(
                    self.lines,
                    index,
                    self.body,
                    self.rules,
                    self.cells_left,
                ) {
                    TableScan::Table(block, count) => {
                        let bbox = lines_bbox(self.lines.get(index..index + count).unwrap_or(&[]));
                        out.push(PositionedBlock { block, bbox });
                        index += count;
                        continue;
                    }
                    TableScan::Refused(end) => self.no_table_until = end,
                    TableScan::None => {}
                }
            }
            let Some(line) = self.lines.get(index) else {
                break;
            };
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

    fn tagged_runs(&self, lines: std::ops::Range<usize>) -> Vec<(&TextRun, bool)> {
        self.lines
            .get(lines)
            .unwrap_or(&[])
            .iter()
            .flat_map(Line::tagged_runs)
            .collect()
    }

    fn runs(&self, lines: std::ops::Range<usize>) -> Vec<&TextRun> {
        self.lines
            .get(lines)
            .unwrap_or(&[])
            .iter()
            .flat_map(|line| line.runs.iter().copied())
            .collect()
    }

    fn code(&self, start: usize, out: &mut Vec<PositionedBlock>) -> usize {
        let mut end = start + 1;
        while let (Some(prev), Some(cur)) = (self.lines.get(end - 1), self.lines.get(end))
            && cur.monospace()
            && prev.y - cur.y < 3.0 * cur.size
        {
            end += 1;
        }
        let slice = self.lines.get(start..end).unwrap_or(&[]);
        let x0 = slice
            .iter()
            .map(|line| line.x0)
            .fold(f64::INFINITY, f64::min);
        let mut text = String::new();
        for (offset, line) in slice.iter().enumerate() {
            if offset > 0 {
                text.push('\n');
            }
            let Some(&first) = line.runs.first() else {
                continue;
            };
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
        out.push(PositionedBlock {
            block: Block::code_block(Attr::default(), text.into()),
            bbox: lines_bbox(slice),
        });
        end - start
    }

    fn heading(&self, start: usize, level: i64, out: &mut Vec<PositionedBlock>) -> usize {
        let start_size = self.lines.get(start).map_or(0.0, |l| l.size);
        let mut end = start + 1;
        while end - start < 3
            && let (Some(prev), Some(cur)) = (self.lines.get(end - 1), self.lines.get(end))
            && self.heading_level(cur) == Some(level)
            && (cur.size - start_size).abs() < 0.05 * start_size
            && self.close(prev, cur)
        {
            end += 1;
        }
        let plain = self.runs(start..end);
        let tagged = self.tagged_runs(start..end);
        let inlines = assemble_with_scripts(&tagged, Ignore::uniform(&plain));
        if !inlines.is_empty() {
            out.push(PositionedBlock {
                block: Block::header(level, Attr::default(), inlines),
                bbox: lines_bbox(self.lines.get(start..end).unwrap_or(&[])),
            });
        }
        end - start
    }

    fn list(&self, start: usize, first: Marker, out: &mut Vec<PositionedBlock>) -> usize {
        let ordered = matches!(first, Marker::Number(..));
        let mut items: Vec<std::ops::Range<usize>> = Vec::new();
        let mut index = start;
        while let Some(line) = self.lines.get(index) {
            let Some(kind) = marker(&line.text()) else {
                break;
            };
            if matches!(kind, Marker::Number(..)) != ordered {
                break;
            }
            if index > start
                && let Some(prev) = self.lines.get(index - 1)
                && !self.close_item(prev, line)
            {
                break;
            }
            let mut end = index + 1;
            while let (Some(prev), Some(next)) = (self.lines.get(end - 1), self.lines.get(end)) {
                if marker(&next.text()).is_some()
                    || next.x0 <= line.x0 + 0.3 * line.size
                    || !self.close(prev, next)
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
                let mut inlines =
                    assemble_with_scripts(&self.tagged_runs(range.clone()), Ignore::default());
                strip_marker(&mut inlines);
                vec![Block::Para(inlines)]
            })
            .collect();
        tighten(&mut bodies);
        let block = match first {
            Marker::Number(start_number, delim) => Block::ordered_list(
                ListAttributes {
                    start: start_number,
                    style: ListNumberStyle::Decimal,
                    delim,
                },
                bodies,
            ),
            Marker::Bullet => Block::BulletList(bodies),
        };
        out.push(PositionedBlock {
            block,
            bbox: lines_bbox(self.lines.get(start..index).unwrap_or(&[])),
        });
        index - start
    }

    /// Returns `true` when a list item follows the line before with list
    /// spacing: at most two paragraph gaps.
    fn close_item(&self, line: &Line<'_>, next: &Line<'_>) -> bool {
        let delta = line.y - next.y;
        delta > 0.0 && delta <= 2.0 * self.paragraph_gap
    }

    fn paragraph(&self, start: usize, out: &mut Vec<PositionedBlock>) -> usize {
        let mut end = start + 1;
        while let (Some(previous), Some(next)) = (self.lines.get(end - 1), self.lines.get(end)) {
            let ratio = next.size / previous.size.max(0.1);
            if !self.close(previous, next)
                || !(0.85..=1.15).contains(&ratio)
                || next.monospace()
                || self.heading_level(next).is_some()
                || marker(&next.text()).is_some()
                || is_caption_text(&next.text())
                || next.spans.len() > 1
            {
                break;
            }
            end += 1;
        }
        let inlines = assemble_with_scripts(&self.tagged_runs(start..end), Ignore::default());
        if !inlines.is_empty() {
            out.push(PositionedBlock {
                block: Block::Para(inlines),
                bbox: lines_bbox(self.lines.get(start..end).unwrap_or(&[])),
            });
        }
        end - start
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
            rtl_ordered: false,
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
        let boxes = vec![[0.0, 0.0, 612.0, 792.0]; 4];
        let ignored = running_header_footer_runs(&pages, &boxes, 10.0);
        for set in &ignored {
            assert!(set.contains(&0), "running header should be ignored");
            assert!(!set.contains(&1), "body text must be kept");
            assert!(set.contains(&2), "running footer should be ignored");
        }
    }

    #[test]
    fn running_header_normalization_preserves_roman_suffix_body_lines() {
        assert_eq!(normalize_running_text("iv"), "#");
        assert_eq!(normalize_running_text("IV"), "#");
        assert_eq!(normalize_running_text("- iv -"), "- # -");
        assert_eq!(normalize_running_text("Page iv"), "page #");
        assert_eq!(normalize_running_text("p. IV"), "p. #");

        assert_eq!(
            normalize_running_text("Treatment group I"),
            "treatment group i"
        );
        assert_eq!(
            normalize_running_text("Treatment group II"),
            "treatment group ii"
        );
        assert_eq!(
            normalize_running_text("Treatment group III"),
            "treatment group iii"
        );

        let pages: Vec<PageContent> = ["I", "II", "III"]
            .into_iter()
            .enumerate()
            .map(|(i, suffix)| PageContent {
                runs: vec![
                    run(
                        &format!("Treatment group {suffix}"),
                        72.0,
                        720.0,
                        120.0,
                        10.0,
                        false,
                    ),
                    run(
                        &format!("Body details for group {suffix} on page {}.", i + 1),
                        72.0,
                        706.0,
                        240.0,
                        10.0,
                        false,
                    ),
                ],
                ..PageContent::default()
            })
            .collect();
        let boxes = vec![[0.0, 0.0, 612.0, 792.0]; 3];
        let ignored = running_header_footer_runs(&pages, &boxes, 10.0);
        for (i, set) in ignored.iter().enumerate() {
            assert!(
                set.is_empty(),
                "page {i} body lines must not be stripped: {set:?}"
            );
        }
    }
}
